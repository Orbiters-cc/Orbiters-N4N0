//! From a pose by meaning to this avatar's bones: roles, neutral stand, two-bone IK, look-at, face.
use crate::face::Faces;
use crate::format::{Character, EyeLook, ShapeAt};
use crate::frame::{Foot, Frame, Hand, Over, Reach, Root, Space};
use crate::gaze::{Turn, Want, soft_limit};
use crate::measure::{ArmBones, Body, Bones, LegBones, Missing, close_legs, measure, toes_bend, upright};
use crate::pose::{Arm, Fingers, J, Leg};
use crate::skeleton::Skeleton;
use glam::{Mat3, Quat, Vec3};

/// A part of the body, for hanging effects and asking places.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// The ground under the character.
    Root,
    Hips,
    Spine,
    Chest,
    UpperChest,
    /// The same place, for what is worn there: no hand that is moved takes it along.
    Clothes,
    Neck,
    Head,
    EyeL,
    EyeR,
    Mouth,
    ShoulderL,
    ShoulderR,
    UpperArmL,
    UpperArmR,
    ForearmL,
    ForearmR,
    /// The middle of the palm.
    HandL,
    HandR,
    IndexTipL,
    IndexTipR,
    ThighL,
    ThighR,
    ShinL,
    ShinR,
    /// The ankle.
    FootL,
    FootR,
    /// The ball of the foot, on the sole.
    BallL,
    BallR,
    TailBase,
    TailMid,
    TailTip,
    EarTipL,
    EarTipR,
}
pub const PARTS: [Part; 33] = {
    use Part::*;
    [
        Root, Hips, Spine, Chest, UpperChest, Neck, Head, EyeL, EyeR, Mouth, ShoulderL, ShoulderR, UpperArmL, UpperArmR, ForearmL, ForearmR, HandL, HandR,
        IndexTipL, IndexTipR, ThighL, ThighR, ShinL, ShinR, FootL, FootR, BallL, BallR, TailBase, TailMid, TailTip, EarTipL, EarTipR,
    ]
};

#[derive(Clone, Debug, Default)]
struct ArmRig {
    b: ArmBones,
    finger_dir: [Vec3; 5],
    /// Wrist to the middle of the palm, neutral.
    palm: Vec3,
    /// The way the upper arm lies in the mesh, and what takes the hanging one back there.
    lay: Vec3,
    laid: Quat,
}

/// Shoulder blade and collarbone come along as an arm rises, a little at first and more from the height of the shoulder on: (the
/// arm from hanging down, the shoulder up), degrees.
pub(crate) const RISES: [(f32, f32); 7] = [(0.0, -5.0), (30.0, -3.0), (60.0, 3.0), (90.0, 11.0), (120.0, 21.0), (150.0, 32.0), (180.0, 40.0)];

/// The shoulder for an arm that goes this way from it, in the chest's axes: (up, ahead), degrees.
fn raised(dir: Vec3) -> (f32, f32) {
    let up = dir.normalize_or(-Vec3::Y).dot(-Vec3::Y).clamp(-1.0, 1.0).acos().to_degrees();
    (crate::anim::curve(up, &RISES), 10.0 * dir.z.clamp(-0.6, 1.0))
}
/// No elbow folds further than 149 degrees: a hand wanted nearer to the shoulder stops there.
fn folded(l1: f32, l2: f32) -> f32 {
    (l1 * l1 + l2 * l2 - 2.0 * l1 * l2 * 0.857).max(0.0).sqrt()
}
/// The elbow from the shoulder, the wrist `dist` away along `dir`.
fn elbow_at(l1: f32, l2: f32, dist: f32, dir: Vec3, side: Vec3) -> Vec3 {
    let along = (l1 * l1 - l2 * l2 + dist * dist) / (2.0 * dist);
    dir * along + side * (l1 * l1 - along * along).max(0.0).sqrt()
}
/// The forearm on an upper arm turned by `up`, when it goes along `way`: an elbow is a hinge.
fn hinged(up: Quat, way: Vec3) -> Quat {
    up * Quat::from_rotation_x(-(up * -Vec3::Y).angle_between(way))
}
/// The same, from the `side` the elbow is on. (A forearm shorter than the upper arm, folded far, would be the other way round there.)
fn fore_on(up: Quat, way: Vec3, side: Vec3) -> Quat {
    let q = onto(-Vec3::Y, -Vec3::Z, way, side);
    if (up * Vec3::X).dot(q * Vec3::X) < 0.0 { hinged(up, way) } else { q }
}
/// How far a shoulder turns its elbow, degrees from where that points on an arm held out to the side with the palm down: until the
/// elbow points up, until it points down and a little further. An arm that hangs, and not ahead, goes on in until its hand is behind the
/// back.
const TURNS_IN: f32 = 75.0;
const TURNS_OUT: f32 = 105.0;
fn turns_in(at: Vec3) -> f32 {
    let at = at.normalize_or(-Vec3::Y);
    TURNS_IN + 70.0 * crate::anim::smooth((-at.y - 0.2) / 0.5) * crate::anim::smooth((0.1 - at.z) / 0.3)
}
/// How far it is turned when the elbow is at `at` from the shoulder and points to `side`, in the chest's axes: in is more than 0.
fn turned_in(sg: f32, at: Vec3, side: Vec3) -> f32 {
    let along = at.normalize_or(-Vec3::Y);
    let own = Quat::from_rotation_arc(Vec3::X * sg, along) * -Vec3::Z;
    sg * own.cross(side).dot(along).atan2(own.dot(side)).to_degrees()
}
/// How far that is from the middle of what a shoulder does there, and how far it does it each way.
fn from_middle(at: Vec3, turned: f32) -> (f32, f32) {
    let most_in = turns_in(at);
    let x = turned - (most_in - TURNS_OUT) * 0.5;
    (x - 360.0 * (x / 360.0).round(), (most_in + TURNS_OUT) * 0.5)
}
/// What is to be added to it for a shoulder that does it: nothing as far as it turns, and past there more and more, so that from the
/// middle's far side it goes to the middle, whichever way it came.
fn back_in(at: Vec3, turned: f32) -> f32 {
    const SOFT: f32 = 20.0;
    let (x, most) = from_middle(at, turned);
    let (own, back) = (x.abs(), most * (180.0 - x.abs()) / (180.0 - most));
    let least = own.min(back) - (SOFT - (own - back).abs()).max(0.0).powi(2) / (4.0 * SOFT);
    least.copysign(x) - x
}
/// How far a forearm turns the hand each way from thumb ahead, degrees: palm up, palm down.
const PALM_UP: f32 = 88.0;
const PALM_DOWN: f32 = 86.0;
/// An arm that is almost straight turns at the shoulder too: so much more each way.
const STRAIGHT_TURNS: f32 = 65.0;
/// How far a wrist bends: toward the palm or the back of the hand, toward the thumb, toward the little finger.
const FOLDS: f32 = 66.0;
const TO_THUMB: f32 = 26.0;
const TO_LITTLE: f32 = 38.0;

/// A hand on its forearm, degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wrist {
    /// Turned about the forearm: 0 with the thumb ahead as the arm hangs, + palm down (back), - palm up (ahead).
    pub turn: f32,
    /// Bent toward the palm, - toward the back of the hand.
    pub fold: f32,
    /// Bent toward the thumb, - toward the little finger.
    pub side: f32,
    /// How straight the arm is: 0 bent, 1 in one line, where the shoulder turns it as well.
    pub straight: f32,
}
impl Wrist {
    /// The hand `on` a forearm (both as the arm hangs), arm side `sg`.
    fn of(on: Quat, sg: f32, straight: f32) -> Self {
        let on = if on.w < 0.0 { -on } else { on };
        let turn = 2.0 * on.y.atan2(on.w);
        // (The rest is a turn about an axis across the forearm.)
        let rest = (Quat::from_rotation_y(-turn) * on).normalize().to_scaled_axis();
        let a = turn.to_degrees() * -sg;
        Self { turn: a - 360.0 * ((a - 0.5 * (PALM_DOWN - PALM_UP)) / 360.0).round(), fold: rest.z.to_degrees() * -sg, side: -rest.x.to_degrees(), straight }
    }
    fn quat(&self, sg: f32) -> Quat {
        Quat::from_rotation_y(-sg * deg(self.turn)) * Quat::from_scaled_axis(Vec3::new(-deg(self.side), 0.0, -sg * deg(self.fold)))
    }
    fn mix(self, o: Self, k: f32) -> Self {
        let m = |a: f32, b: f32| a + (b - a) * k;
        Self { turn: m(self.turn, o.turn), fold: m(self.fold, o.fold), side: m(self.side, o.side), straight: m(self.straight, o.straight) }
    }
    /// The nearest a hand comes to it: up to its limits as it is, then softly up to them.
    fn eased(self) -> Self {
        let more = STRAIGHT_TURNS * self.straight;
        let soft = |x: f32, low: f32, high: f32| if x > 0.0 { crate::gaze::soft_limit(x, high) } else { crate::gaze::soft_limit(x, low) };
        // (Right behind itself it comes from one side and from the other: there it lies between.)
        let mid = 0.5 * (PALM_DOWN - PALM_UP);
        let from = (self.turn - mid).abs();
        let turn = soft(self.turn, PALM_UP + more, PALM_DOWN + more);
        let turn = mid + (turn - mid) * (1.0 - crate::anim::smooth((from - 128.0) / 52.0));
        // (So does one laid right back on its forearm, whose turn is anything.)
        let calm = self.calm();
        Self { turn: mid + (turn - mid) * calm, fold: soft(self.fold, FOLDS, FOLDS) * calm, side: soft(self.side, TO_LITTLE, TO_THUMB) * calm, ..self }
    }
    /// 1, and 0 for a hand laid right back on its forearm, which no wrist does.
    fn calm(&self) -> f32 {
        1.0 - crate::anim::smooth((self.fold.hypot(self.side) - 120.0) / 55.0)
    }
    /// How many degrees it is past what an arm does.
    pub fn over(&self) -> f32 {
        let more = STRAIGHT_TURNS * self.straight;
        let past = |x: f32, low: f32, high: f32| (x - high).max(-low - x).max(0.0);
        past(self.turn, PALM_UP + more, PALM_DOWN + more).max(past(self.fold, FOLDS, FOLDS)).max(past(self.side, TO_LITTLE, TO_THUMB))
    }
    /// What it costs to hold it there: nothing in the middle, more and more toward the limits and past them.
    fn cost(&self) -> f32 {
        let more = STRAIGHT_TURNS * self.straight;
        let past = |x: f32, low: f32, high: f32| (x - 0.7 * high).max(-0.7 * low - x).max(0.0);
        // (Far past them it is all the same, else an elbow would be thrown over for the lesser of two impossible hands.)
        const MOST: f32 = 30.0;
        let of = |x: f32| (MOST * (x / MOST).tanh()).powi(2);
        of(past(self.turn, PALM_UP + more, PALM_DOWN + more)) + of(past(self.fold, FOLDS, FOLDS)) + of(past(self.side, TO_LITTLE, TO_THUMB))
    }
}

/// How far to a side of its upper arm's front a forearm is folded at most, as that is seen: the bone of an upper arm has a part only of
/// what the shoulder turns.
const BESIDE: f32 = 58.0;

/// An elbow as it is seen, degrees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Elbow {
    /// 0 in one line.
    pub bend: f32,
    /// How far the forearm leaves the plane its upper arm folds it in, and how far it is behind that arm.
    pub beside: f32,
    pub back: f32,
    /// How far the shoulder turns it, in is more than 0; and how much of that is more than one does ([`TURNS_IN`]).
    pub turn: f32,
    pub past: f32,
}
/// How far an arm as long as `all` reaches for something `far` away: the last of it comes slowly, or its elbow would snap out where what it
/// follows comes near again.
fn stretched(far: f32, all: f32) -> f32 {
    let (from, most) = (all * 0.97, all * 0.998);
    if far <= from { far } else { most - (most - from) * (-(far - from) / (most - from)).exp() }
}
/// How straight an arm is whose wrist is `dist` from its shoulder.
fn straight(l1: f32, l2: f32, dist: f32) -> f32 {
    crate::anim::smooth((dist / (l1 + l2) - 0.93) / 0.06)
}

/// What a hand's goals are measured from.
struct HeldBy {
    chest: Quat,
    head: Quat,
    pelvis: Quat,
    root: Root,
}

/// How much of the upper arm's turn about itself (degrees, -180 to 180) its bone has. Half: the mesh has no bones to share a turn
/// among, and all of it in one place wrings the shoulder like a cloth; the other half is taken at the elbow. A half turn and its
/// opposite are the same, so near those it has all of it.
fn upper_turn(a: f32) -> f32 {
    a * (0.5 + 0.5 * crate::anim::smooth((a.abs() - 105.0) / 75.0))
}

#[derive(Clone, Debug, Default)]
struct LegRig {
    b: LegBones,
    /// Rest directions, thigh and shin.
    d_thigh: Vec3,
    d_shin: Vec3,
    stand: Vec3,
    toes_bend: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Rig {
    /// The hips' height in metres: the unit the animations count in.
    pub unit: f32,
    pub body: Body,
    /// The soles above the avatar's own origin, metres.
    pub floor: f32,
    /// The scale the avatar has in its scene.
    scale: Vec3,
    pub hips: usize,
    trunk: Vec<(usize, u8)>,
    head: usize,
    neck: Option<usize>,
    chest: usize,
    eyes: [Option<usize>; 2],
    /// The jaw's bone, where it has one.
    jaw: Option<usize>,
    arms: [ArmRig; 2],
    arm_clearance: f32,
    lap: crate::lap::Lap,
    legs: [LegRig; 2],
    pub tails: Vec<Vec<usize>>,
    /// What they are like, one for each.
    pub(crate) tail_shapes: Vec<crate::tail::Shape>,
    ears: [Option<usize>; 2],
    /// Where they begin, on an avatar whose ears have bones and no shapes.
    ear_turns: [Option<usize>; 2],
    /// Bones the humanoid map moves: no PhysBone takes them.
    pub human: Vec<bool>,
    /// Neutral world rotation of every bone.
    n: Vec<Quat>,
    rest_world: Vec<Vec3>,
    eye_mid: Vec3,
    view: Vec3,
    mouth: Vec3,
    pub faces: Faces,
    look: EyeLook,
    /// How far the eyes go up, down, left and right, degrees.
    eye_reach: [f32; 4],
}

/// A blend shape and its weight at this moment.
pub type Shaped = (ShapeAt, f32);

/// Turns basis (a, b) into basis (c, d): a onto c exactly, b as near d as that allows.
pub(crate) fn onto(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> Quat {
    let basis = |x: Vec3, y: Vec3| {
        let x = x.normalize_or(Vec3::Y);
        let y = (y - x * x.dot(y)).normalize_or(x.any_orthonormal_vector());
        Mat3::from_cols(x, y, x.cross(y))
    };
    Quat::from_mat3(&(basis(c, d) * basis(a, b).transpose())).normalize()
}

fn deg(x: f32) -> f32 {
    x.to_radians()
}
/// Pitch, yaw, lean of the trunk as a turn in the character's axes.
fn joint(a: J) -> Quat {
    Quat::from_rotation_y(deg(a.yaw)) * Quat::from_rotation_x(deg(a.pitch)) * Quat::from_rotation_z(-deg(a.lean))
}

impl ArmRig {
    /// Where an upper arm turned by `q` against the chest points, and how far that turns it about itself, degrees: against the short
    /// way there from how it lies in the mesh, on which its skin is not wrung.
    fn turned(&self, q: Quat) -> (Vec3, f32) {
        let dir = (q * -Vec3::Y).normalize_or(-Vec3::Y);
        let own = q * (Quat::from_rotation_arc(self.lay, dir) * self.laid).inverse();
        let a = 2.0 * dir.dot(Vec3::new(own.x, own.y, own.z)).atan2(own.w).to_degrees();
        (dir, a - 360.0 * (a / 360.0).round())
    }
}

/// Most of the way from how a hand would lie by itself to how it is wanted. Where these look opposite ways, all of it: a part of
/// that way is on one side of it in one frame and on the other in the next.
fn turned(own: Quat, want: Quat, by: f32) -> Quat {
    let opposite = crate::anim::smooth((own.angle_between(want).to_degrees() - 140.0) / 35.0);
    own.slerp(want, by + (1.0 - by) * opposite * crate::anim::smooth(by * 1.2)).normalize()
}

/// Between two ways an upper arm lies on the chest: the short way; and where they are half a turn apart, so that either way is as short
/// as the other, always the one past an arm that hangs.
fn swung(a: Quat, b: Quat, by: f32) -> Quat {
    let short = a.slerp(b, by);
    let opposite = 1.0 - crate::anim::smooth((a.dot(b).abs() - 0.08) / 0.16);
    if opposite <= 0.0 {
        return short.normalize();
    }
    let [a, b] = [a, b].map(|q| if q.w < 0.0 { -q } else { q });
    let all = a.dot(b).clamp(-1.0, 1.0).acos();
    let past = (a * ((1.0 - by) * all).sin() + b * (by * all).sin()).normalize();
    short.slerp(past, opposite).normalize()
}

impl Rig {
    /// The avatar's own skeleton, upright at the origin, and how it is moved.
    pub fn new(c: &Character) -> Result<(Self, Skeleton), Missing> {
        let mut s = upright(c);
        let bones = Bones::find(c, &s)?;
        crate::feet::put_down(c, &mut s, &bones);
        close_legs(c, &mut s, &bones);
        let w: Vec<Vec3> = (0..s.len()).map(|i| s.world_pos(i)).collect();
        let mut n: Vec<Quat> = s.world_rot.clone();
        let tall = (w[bones.hips].y - w[bones.legs[0].foot].y).abs().max(1e-4);
        let mut arms: [ArmRig; 2] = Default::default();
        for (k, b) in bones.arms.iter().enumerate() {
            let sg = if k == 0 { -1.0 } else { 1.0 };
            let down = -Vec3::Y;
            let way = |a: usize, b: usize, or: Vec3| (w[b] - w[a]).normalize_or(or);
            let straight = |from: usize, to: usize| Quat::from_rotation_arc(way(from, to, down), down) * s.world_rot[from];
            n[b.upper] = straight(b.upper, b.fore);
            n[b.fore] = straight(b.fore, b.hand);
            // The palm looks where the fingers fold: across the knuckles, away from the back of the hand.
            let mid = b.fingers[2].first().or(b.fingers[1].first()).copied();
            let arm = way(b.fore, b.hand, down);
            let along = mid.map_or(arm, |m| way(b.hand, m, arm));
            let across = match (b.fingers[1].first(), b.fingers[4].first().or(b.fingers[3].first())) {
                (Some(&i), Some(&p)) => way(p, i, Vec3::Z),
                _ => Vec3::Z,
            };
            // Thumb side is forward in the neutral hand; the palm then looks to the thigh.
            let qh = onto(along, across, down, Vec3::Z);
            n[b.hand] = qh * s.world_rot[b.hand];
            let mut finger_dir = [down; 5];
            for (f, joints) in b.fingers.iter().enumerate() {
                for &j in joints {
                    n[j] = qh * s.world_rot[j];
                }
                if let [a, b, ..] = joints[..] {
                    finger_dir[f] = qh * way(a, b, along);
                }
            }
            let palm = mid.map_or(down * 0.05 * tall, |m| qh * (w[m] - w[b.hand]) * 0.75) + Vec3::X * -sg * 0.018 * tall;
            let lay = way(b.upper, b.fore, down);
            arms[k] = ArmRig { b: b.clone(), finger_dir, palm, lay, laid: Quat::from_rotation_arc(lay, down).inverse() };
        }
        let m = measure(c, &s, &bones, arms[0].palm.length())?;
        let view = seen_from(c, &m, bones.head);
        let (unit, w) = (m.unit, m.at);
        let legs = [0, 1].map(|k| {
            let b = bones.legs[k].clone();
            let sg = if k == 0 { -1.0 } else { 1.0 };
            LegRig {
                d_thigh: (w[b.shin] - w[b.thigh]).normalize_or(-Vec3::Y),
                d_shin: (w[b.foot] - w[b.shin]).normalize_or(-Vec3::Y),
                stand: Vec3::new(sg * (w[b.foot].x * sg / unit).clamp(0.03, 0.3), 0.0, w[b.foot].z / unit),
                toes_bend: toes_bend(&w, &bones, k, m.body.toe, unit),
                b,
            }
        });
        let look = eye_look(c, &s, &bones);
        let ang = |p: (Quat, Quat)| look.straight.0.angle_between(p.0).max(look.straight.1.angle_between(p.1)).to_degrees();
        let mut human = vec![false; s.len()];
        bones.human().for_each(|b| human[b] = true);
        let tail_shapes = bones.tails.iter().zip(crate::measure::thick(c, &s, &bones.tails, unit)).map(|(t, (thick, seen))| {
            let at: Vec<Vec3> = t.iter().map(|&i| w[i] / unit).collect();
            let mut along: Vec<Vec3> = at.windows(2).map(|p| p[1] - p[0]).collect();
            // (The last bone's own end: a little less than the piece before it.)
            along.push(along.last().map_or(-Vec3::Z * 0.05, |v| *v * 0.8));
            crate::tail::Shape { along, thick, hangs: crate::tail::at_rest(&at, seen), seen }
        });
        let tail_shapes = tail_shapes.collect();
        let faces = Faces::find(c);
        let rig = Self {
            unit,
            tail_shapes,
            body: m.body,
            floor: m.floor,
            scale: s.rest_scale[0],
            hips: bones.hips,
            chest: bones.trunk[bones.trunk.len() - 1].0,
            trunk: bones.trunk,
            head: bones.head,
            neck: bones.neck,
            eyes: bones.eyes,
            jaw: c.bone(crate::format::HumanBone::Jaw).filter(|b| *b != bones.head && s.under(*b, bones.head)),
            arms,
            arm_clearance: m.arm_clearance,
            lap: m.lap,
            legs,
            tails: bones.tails,
            ears: bones.ears.map(|e| e.map(|e| e.1)),
            ear_turns: if faces.has_ears() { [None; 2] } else { bones.ears.map(|e| e.map(|e| e.0)) },
            human,
            n,
            rest_world: w,
            view,
            eye_mid: m.eye_mid,
            mouth: m.mouth,
            faces,
            eye_reach: [ang(look.up), ang(look.down), ang(look.left), ang(look.right)],
            look,
        };
        Ok((rig, s))
    }

    /// A place given on the body the animations were composed on ([`Body::REFERENCE`]), on this one: a hand that lay on a
    /// knee, a cheek or the other arm there lies on it here.
    pub fn fit(&self, space: Space, p: Vec3) -> Vec3 {
        let (b, r) = (&self.body, &Body::REFERENCE);
        let by = |b: f32, r: f32| (b / r.max(1e-4)).clamp(0.4, 2.5);
        match space {
            Space::Head => {
                let z = if p.z > 0.0 { by(b.head_front, r.head_front) } else { by(b.head_back, r.head_back) };
                Vec3::new(p.x * by(b.head_side, r.head_side), b.eyes_up + (p.y - r.eyes_up) * by(b.head_up, r.head_up), p.z * z)
            }
            Space::Chest => {
                let up = by(b.shoulders - 1.0, r.shoulders - 1.0);
                let ahead = by(b.chest_front, r.chest_front);
                Vec3::new(
                    p.x * by(b.shoulder_half, r.shoulder_half),
                    b.shoulders_up + (p.y - r.shoulders_up) * up,
                    b.shoulders_ahead + (p.z - r.shoulders_ahead) * ahead,
                )
            }
            Space::Hips => Vec3::new(p.x * by(b.hip_side, r.hip_side), p.y * self.wide(), p.z * by(b.waist_front, r.waist_front)),
            Space::Root | Space::Stage => {
                // Up the body by its landmarks: sole, knee, hips, shoulders, eyes, top.
                let marks = |b: &Body| [0.0, b.ankle + b.shin, 1.0, b.shoulders.max(1.05), b.eyes.max(b.shoulders + 0.05), b.height.max(b.eyes + 0.05)];
                let (to, from) = (marks(b), marks(r));
                let i = from.iter().rposition(|y| *y <= p.y).unwrap_or(0).min(4);
                let y = if p.y < 0.0 { p.y } else { to[i] + (p.y - from[i]) * (to[i + 1] - to[i]) / (from[i + 1] - from[i]) };
                let high = crate::anim::smooth(crate::anim::remap(p.y, 0.6, 1.2, 0.0, 1.0));
                let (low, high_x) = (by(b.stand_half, r.stand_half), by(b.shoulder_half, r.shoulder_half));
                Vec3::new(p.x * (low + (high_x - low) * high), y, p.z * (1.0 + (by(b.arm, r.arm) - 1.0) * high))
            }
        }
    }

    /// How thick it is at the hips against the body the animations were composed on.
    pub fn wide(&self) -> f32 {
        (self.body.hip_side / Body::REFERENCE.hip_side).clamp(0.6, 1.6)
    }

    /// Where the feet are when the character stands at `root`, `width` 1 as modelled, toes turned `out` degrees.
    pub fn feet(&self, root: &Root, width: f32, out: f32) -> [Foot; 2] {
        [0, 1].map(|k| {
            let s = self.legs[k].stand * Vec3::new(width, 1.0, 1.0);
            Foot { hold: 1.0, pos: root.point(s), yaw: root.yaw + if k == 0 { -out } else { out }, roll: 0.0, bank: 0.0, knee_out: 0.0 }
        })
    }

    /// How thick its tail is where this bone or what hangs from it is, hip heights; none: it is not of a tail.
    pub(crate) fn thick_at(&self, s: &Skeleton, bone: usize) -> Option<f32> {
        self.tails.iter().zip(&self.tail_shapes).find_map(|(t, shape)| t.iter().rposition(|&b| s.under(bone, b)).map(|k| shape.thick[k]))
    }

    /// The bone its head hangs from: hair, ears and hats too.
    pub fn head_bone(&self) -> usize {
        self.head
    }

    /// Of each arm: shoulder, upper arm, forearm, hand.
    pub(crate) fn arm_bones(&self) -> [[Option<usize>; 4]; 2] {
        [0, 1].map(|k: usize| {
            let b = &self.arms[k].b;
            [b.shoulder, Some(b.upper), Some(b.fore), Some(b.hand)]
        })
    }
    /// The bones its ears are laid back, let down and pricked up with, where its face has no shapes for that.
    pub(crate) fn ear_turns(&self) -> impl Iterator<Item = usize> + '_ {
        self.ear_turns.iter().flatten().copied()
    }
    /// The bones at the tips of its ears.
    pub(crate) fn ear_tips(&self) -> [Option<usize>; 2] {
        self.ears
    }

    /// The bones by joint, as [`crate::wear`] numbers them.
    pub(crate) fn joints(&self) -> [Option<usize>; crate::wear::body::JOINTS] {
        use crate::wear::body::{HEAD, NECK, arm, leg};
        let mut out = [None; crate::wear::body::JOINTS];
        for (b, k) in &self.trunk {
            out[usize::from(*k)] = Some(*b);
        }
        (out[NECK], out[HEAD]) = (self.neck, Some(self.head));
        for k in 0..2 {
            let (a, l) = (&self.arms[k].b, &self.legs[k].b);
            for (i, b) in [a.shoulder, Some(a.upper), Some(a.fore), Some(a.hand)].into_iter().enumerate() {
                out[arm(k) + i] = b;
            }
            for (i, b) in [Some(l.thigh), Some(l.shin), Some(l.foot), l.toes].into_iter().enumerate() {
                out[leg(k) + i] = b;
            }
        }
        out
    }
    /// How far the eyes turn: up, down, left, right, degrees.
    pub(crate) fn eyes_reach(&self) -> [f32; 4] {
        self.eye_reach
    }
    /// Every bone's neutral turn, and its place at rest above the soles.
    pub(crate) fn neutral(&self) -> (&[Quat], &[Vec3]) {
        (&self.n, &self.rest_world)
    }
    /// Which way thigh and shin lead at rest.
    pub(crate) fn leg_ways(&self, k: usize) -> [Vec3; 2] {
        [self.legs[k].d_thigh, self.legs[k].d_shin]
    }
    /// How its thighs lie while it sits.
    pub(crate) fn lap(&self) -> crate::lap::Lap {
        self.lap
    }

    /// How far beside the middle their skin reaches then where a hand beside the hips is, in the measure of [`Space::Hips`].
    pub(crate) fn beside_lap(&self) -> f32 {
        self.lap.beside / self.unit / (self.body.hip_side / Body::REFERENCE.hip_side).clamp(0.4, 2.5)
    }
    /// The hip joints above the soles at rest, hip heights.
    pub(crate) fn hip_joint(&self) -> f32 {
        self.rest_world[self.legs[0].b.thigh].y / self.unit
    }
    /// Its hips and its right hip joint as it was modelled, over where it stands.
    pub(crate) fn hips_and_joint(&self) -> (Vec3, Vec3) {
        (self.rest_world[self.hips] / self.unit, self.rest_world[self.legs[1].b.thigh] / self.unit)
    }
    /// 1 where the toes stay on the ground while the heel rises, 0 for a paw.
    pub(crate) fn toes_bend(&self, k: usize) -> f32 {
        self.legs[k].toes_bend
    }
    /// The view point the avatar's maker chose, above the soles; between its eyes where that is nowhere near its head.
    pub(crate) fn view(&self) -> Vec3 {
        self.view
    }
    pub(crate) fn own_scale(&self) -> Vec3 {
        self.scale
    }
    /// An upper arm turned by `d` with a part only of the turn about itself, which is what its bone gets.
    pub(crate) fn upper_arm_turn(&self, k: usize, chest: Quat, d: Quat) -> Quat {
        let (r, q) = (&self.arms[k], chest.inverse() * d);
        let (dir, a) = r.turned(q);
        // (Straight against the way it lies in the mesh every way there is as short: it keeps the turn it has.)
        let sure = 1.0 - crate::anim::smooth((r.lay.angle_between(dir).to_degrees() - 135.0) / 35.0);
        chest * Quat::from_axis_angle(dir, deg((upper_turn(a) - a) * sure)) * q
    }
    /// The fingers of hand `k`, which is turned by `d_hand`, its bones up to date.
    pub(crate) fn close_hand(&self, s: &mut Skeleton, k: usize, f: &Fingers, d_hand: Quat) {
        self.fingers(s, &self.arms[k], if k == 0 { -1.0 } else { 1.0 }, f, d_hand);
    }

    fn turn(&self, s: &mut Skeleton, bone: usize, d: Quat) {
        s.set_world_rot(bone, d * self.n[bone]);
    }

    /// Writes the frame's pose into the skeleton, the head where it comes to rest. Answers the shape weights the eyes add to the lids.
    pub fn apply(&self, s: &mut Skeleton, f: &Frame) -> Vec<Shaped> {
        self.apply_with(s, f, |want| crate::gaze::settled(want))
    }

    /// The same with the head where `gaze` has it.
    pub fn apply_with(&self, s: &mut Skeleton, f: &Frame, gaze: impl FnOnce(&Want) -> Turn) -> Vec<Shaped> {
        let u = self.unit;
        s.reset_pose();
        let p = &f.pose;
        // Bone 0: where it stands, how it is turned about its hips, squash and stretch.
        let r = &f.root;
        let y = 1.0 + r.stretch;
        let k = (1.0 + r.size).max(0.0);
        let scale = Vec3::new(1.0 / y.max(0.05).sqrt(), y, 1.0 / y.max(0.05).sqrt()) * k;
        let face = r.rot();
        let tumble = Quat::from_rotation_x(deg(r.pitch)) * Quat::from_rotation_z(-deg(r.lean));
        let hip = Vec3::Y * u * k;
        s.local_scale[0] = scale * self.scale;
        s.local_rot[0] = (face * tumble).normalize();
        s.local_pos[0] = r.pos * u + face * (hip - tumble * (hip + Vec3::Y * self.floor * scale.y));
        s.update_world();
        let base = s.local_rot[0];

        // Trunk.
        let hips_at = s.world_pos(self.hips) + base * (p.hips * u * k);
        self.move_to(s, self.hips, hips_at);
        let look = gaze(&self.look_at(s, f));
        let mut d = base;
        // A bone it does not have leaves its share of the bend to the next one below that it has.
        let roles = [p.pelvis, p.spine + look.body * 0.35, p.chest + look.body * 0.4, p.upper_chest + look.body * 0.25];
        for (i, (b, role)) in self.trunk.iter().enumerate() {
            let next = self.trunk.get(i + 1).map_or(4, |t| t.1);
            for a in &roles[usize::from(*role)..usize::from(next)] {
                d *= joint(*a);
            }
            self.turn(s, *b, d);
        }
        let d_chest = d;
        let mut dh = d_chest;
        // What it looks at and how the pose holds it together stay within what a neck does.
        let (mut l, posed) = (look.head, p.neck.yaw + p.head.yaw);
        l.yaw = soft_limit(l.yaw + posed, 84.0) - soft_limit(posed, 84.0);
        if let Some(n) = self.neck {
            // The neck takes its half of a turn, less of a nod, and tilts with it.
            let neck = J { pitch: l.pitch * 0.35, yaw: l.yaw * 0.48, lean: l.lean * 0.6 };
            dh *= joint(p.neck + neck);
            self.turn(s, n, dh);
            dh *= joint(p.head + J { pitch: l.pitch - neck.pitch, yaw: l.yaw - neck.yaw, lean: l.lean - neck.lean });
        } else {
            dh *= joint(p.neck + p.head + l);
        }
        self.turn(s, self.head, dh);
        self.ears_to(s, &f.face);
        let lids = self.eyes(s, f, dh);

        // Tail, before the PhysBones take over.
        for (tail, shape) in self.tails.iter().zip(&self.tail_shapes) {
            let mut dt = base * joint(p.pelvis);
            let rests = crate::tail::Rests::of(dt);
            for (i, &b) in tail.iter().enumerate() {
                let [up, right] = p.tail.turn_at(shape, rests, i);
                dt *= Quat::from_rotation_y(-deg(right)) * Quat::from_rotation_x(deg(up));
                self.turn(s, b, dt);
            }
        }

        for k in 0..2 {
            let (arm, leg) = if k == 0 { (&p.arm_l, &p.leg_l) } else { (&p.arm_r, &p.leg_r) };
            self.arm(s, k, arm, &f.hands[k], f.hand_space[k], &f.over, &HeldBy { chest: d_chest, head: dh, pelvis: base * joint(p.pelvis), root: *r });
            self.leg(s, k, leg, &f.feet[k], base * joint(p.pelvis));
        }
        lids
    }

    fn move_to(&self, s: &mut Skeleton, b: usize, world: Vec3) {
        let p = s.parent(b).map_or(glam::Mat4::IDENTITY, |p| s.world[p]);
        s.local_pos[b] = p.inverse().transform_point3(world);
        s.update_from(b);
    }

    /// Where a hand is wanted, all the way: the shoulder with it, the elbow where it falls, the hand as the goal turns it.
    #[allow(clippy::too_many_arguments)]
    fn reach_for(&self, s: &mut Skeleton, k: usize, a: &Arm, h: &Hand, space: Space, mut d_hand: Quat, held: &HeldBy) -> (Quat, Quat, Quat) {
        let r = &self.arms[k];
        let sg = if k == 0 { -1.0 } else { 1.0 };
        let (chest, root) = (held.chest, held.root);
        let bend = Quat::from_rotation_z(-sg * deg(a.wrist)) * Quat::from_rotation_x(-deg(a.wrist_side));
        let u = self.unit * (1.0 + root.size);
        let (o, q) = match space {
            Space::Stage => (Vec3::ZERO, Quat::IDENTITY),
            Space::Root => (root.pos * self.unit, root.rot()),
            Space::Hips => (s.world_pos(self.hips), held.pelvis),
            Space::Chest => (s.world_pos(self.chest), chest),
            Space::Head => (s.world_pos(self.head), held.head),
        };
        let goal = o + q * (h.pos * u);
        let (mut d_goal, mut hinge) = (Quat::IDENTITY, Quat::IDENTITY);
        // The shoulder follows the elbow, which hangs from the shoulder: each round goes half the way, so that they agree.
        let mut carries = raised(chest.inverse() * (goal - s.world_pos(r.b.upper)).normalize_or(-Vec3::Y));
        for _ in 0..3 {
            if h.turn > 0.0 {
                let want = q * onto(-Vec3::Y, Vec3::X * -sg, h.fingers, h.palm);
                d_hand = turned(d_hand, want, h.turn.min(1.0));
            }
            let wrist = goal - d_hand * r.palm * (1.0 + root.size);
            let (up, ahead) = raised(chest.inverse() * (s.world_pos(r.b.fore) - s.world_pos(r.b.upper)).normalize_or(-Vec3::Y));
            carries = ((carries.0 + up) * 0.5, (carries.1 + ahead) * 0.5);
            self.shoulder(s, k, chest, a.shrug + carries.0, a.reach + carries.1);
            let p0 = s.world_pos(r.b.upper);
            let (l1, l2) = self.arm_long(s, k);
            let to = wrist - p0;
            let dist = stretched(to.length(), l1 + l2).max(folded(l1, l2));
            let dir = to.normalize_or(-Vec3::Y);
            // The elbow falls down, back and a little out. A hand straight the other way from there leaves it no side to
            // fall to: then it goes out.
            let falls = Vec3::new(sg * 0.45, -0.9, -0.55);
            let against = crate::anim::smooth((-(chest.inverse() * dir).dot(falls.normalize()) - 0.92) / 0.07);
            let hint = chest * (falls + Vec3::new(sg * 0.9, 0.0, 0.35) * against);
            let side = (hint - dir * dir.dot(hint)).normalize_or(chest * -Vec3::Z);
            let side = Quat::from_axis_angle(dir, sg * deg(h.elbow_out) * -1.0) * side;
            let want = q * onto(-Vec3::Y, Vec3::X * -sg, h.fingers, h.palm);
            let side = self.elbow_for(k, chest, (l1, l2, dist), dir, side, want, h.turn.clamp(0.0, 1.0));
            let elbow = p0 + elbow_at(l1, l2, dist, dir, side);
            let d_up = onto(-Vec3::Y, -Vec3::Z, elbow - p0, side);
            self.upper_arm(s, k, chest, d_up);
            d_goal = d_up;
            let d_fo = fore_on(d_up, p0 + dir * dist - elbow, side);
            if h.turn <= 0.0 {
                d_hand = d_fo * Quat::from_rotation_y(-sg * deg(a.forearm)) * bend;
            } else {
                let own = d_fo * Quat::from_rotation_y(-sg * deg(a.forearm)) * bend;
                let want = q * onto(-Vec3::Y, Vec3::X * -sg, h.fingers, h.palm);
                d_hand = turned(own, want, h.turn.min(1.0));
            }
            d_hand = (d_fo * Wrist::of(d_fo.inverse() * d_hand, sg, straight(l1, l2, dist)).eased().quat(sg)).normalize();
            hinge = d_fo;
            // The forearm takes half of the hand's twist.
            let rel = d_fo.inverse() * d_hand;
            let tw = Quat::from_xyzw(0.0, rel.y, 0.0, rel.w).normalize();
            let tw = if tw.w < 0.0 { -tw } else { tw };
            let fore = d_fo * Quat::IDENTITY.slerp(tw, 0.5);
            self.turn(s, r.b.fore, fore);
            self.turn(s, r.b.hand, d_hand);
        }
        (d_goal, hinge, d_hand)
    }

    /// The elbow of an arm whose hand is wanted turned like `want`, so `much`: where `side` has it, or as far round from there as the
    /// shoulder needs to do it and the wrist to be at ease. On other arms than those an animation was made with, and wherever a hand is
    /// pulled, one would else be turned over on its forearm, or an elbow fold to a side or backward.
    #[allow(clippy::too_many_arguments)]
    fn elbow_for(&self, k: usize, chest: Quat, (l1, l2, dist): (f32, f32, f32), dir: Vec3, side: Vec3, want: Quat, much: f32) -> Vec3 {
        let sg = if k == 0 { -1.0 } else { 1.0 };
        let line = straight(l1, l2, dist);
        let own = chest.inverse();
        let turned = |at: Vec3, side: Vec3| turned_in(sg, own * at, own * side);
        let past = |at: Vec3, side: Vec3| {
            let (x, most) = from_middle(own * at, turned(at, side));
            (x.abs() - most).max(0.0)
        };
        // How far round from there it is best, degrees, `far` at most.
        let best = |side: Vec3, far: f32, turns: bool| {
            let (mut sum, mut all) = (0.0, 0.0);
            for i in -7..=7 {
                let by = i as f32 * far / 7.0;
                let to = Quat::from_axis_angle(dir, deg(by)) * side;
                let at = elbow_at(l1, l2, dist, dir, to);
                let wrist = if much > 0.0 {
                    let fore = fore_on(onto(-Vec3::Y, -Vec3::Z, at, to), dir * dist - at, to);
                    Wrist::of(fore.inverse() * want, sg, line).cost() * much
                } else {
                    0.0
                };
                let turned = if turns { 8000.0 * (1.0 - (-(past(at, to) / 40.0).powi(2)).exp()) } else { 0.0 };
                let to = own * to;
                // (Not into the ribs, nor over the shoulder.)
                let bad = (-sg * to.x - 0.25).max(0.0) + (to.y - 0.35).max(0.0);
                let cost = wrist + turned + 0.3 * by * by + 6000.0 * bad * bad;
                let w = (-cost / 500.0).max(-60.0).exp();
                sum += w * by;
                all += w;
            }
            // (Where nothing is any good it stays.)
            sum / (all + 1e-12)
        };
        let side = if much > 0.0 { Quat::from_axis_angle(dir, deg(best(side, 45.0, false))) * side } else { side };
        let out = past(elbow_at(l1, l2, dist, dir, side), side);
        if out <= 0.0 {
            return side;
        }
        // Turned further than a shoulder does it: first back as if the arm was straight, which has no sudden other way in it, then as it is
        // folded.
        let back = sg * back_in(own * dir, turned(dir, side)).clamp(-2.0 * out, 2.0 * out);
        let back = back + best(Quat::from_axis_angle(dir, deg(back)) * side, 90.0, true);
        Quat::from_axis_angle(dir, deg(back * crate::anim::smooth(out / 20.0))) * side
    }

    /// How a hand lies on its forearm now.
    pub fn wrist(&self, s: &Skeleton, k: usize) -> Wrist {
        self.lies(s, k).1
    }
    /// The same, and the forearm it lies on with none of its turn.
    fn lies(&self, s: &Skeleton, k: usize) -> (Quat, Wrist) {
        let (r, sg) = (&self.arms[k], if k == 0 { -1.0 } else { 1.0 });
        let [p0, p1, p2] = [r.b.upper, r.b.fore, r.b.hand].map(|b| s.world_pos(b));
        let (dir, dist) = ((p2 - p0).normalize_or(-Vec3::Y), (p2 - p0).length());
        let line = straight((p1 - p0).length(), (p2 - p1).length(), dist);
        let side = (p1 - p0) - dir * dir.dot(p1 - p0);
        let fore = fore_on(onto(-Vec3::Y, -Vec3::Z, p1 - p0, side), p2 - p1, side);
        (fore, Wrist::of(fore.inverse() * (s.world_rot[r.b.hand] * self.n[r.b.hand].inverse()), sg, line))
    }

    /// How a hand lies on the forearm as that is seen, which has half of its turn (counted twice here): where an elbow is pushed about,
    /// or the arm is straight, nothing says which way it is a hinge.
    pub fn seen_wrist(&self, s: &Skeleton, k: usize) -> Wrist {
        let b = &self.arms[k].b;
        let [fore, hand] = [b.fore, b.hand].map(|b| s.world_rot[b] * self.n[b].inverse());
        let (l1, l2) = self.arm_long(s, k);
        let lies = Wrist::of(fore.inverse() * hand, if k == 0 { -1.0 } else { 1.0 }, straight(l1, l2, s.world_pos(b.hand).distance(s.world_pos(b.upper))));
        Wrist { turn: lies.turn * 2.0, ..lies }
    }
    /// A hand past what its wrist does goes back to that; how it is turned then.
    pub(crate) fn unwrung(&self, s: &mut Skeleton, k: usize) -> Option<Quat> {
        let (b, lies) = (&self.arms[k].b, self.seen_wrist(s, k));
        let over = crate::anim::smooth(lies.over() / 6.0);
        (over > 0.0).then(|| {
            let mut to = lies.mix(lies.eased(), over);
            to.turn *= 0.5;
            let q = (s.world_rot[b.fore] * self.n[b.fore].inverse() * to.quat(if k == 0 { -1.0 } else { 1.0 })).normalize();
            self.turn(s, b.hand, q);
            q
        })
    }

    /// How far an upper arm has to turn about itself so that its forearm is folded to its front, or no farther beside that than one is seen
    /// to be, radians. Less and less for an arm that is nearly straight.
    pub(crate) fn rolls(&self, s: &Skeleton, k: usize) -> f32 {
        let b = &self.arms[k].b;
        let up = s.world_rot[b.upper] * self.n[b.upper].inverse();
        let way = up.inverse() * (s.world_pos(b.hand) - s.world_pos(b.fore)).normalize_or(up * -Vec3::Y);
        let (aside, bend) = (way.x.atan2(way.z), (-way.y).clamp(-1.0, 1.0).acos());
        (aside - aside.clamp(-deg(BESIDE), deg(BESIDE))) * crate::anim::smooth((bend - deg(1.0)) / deg(9.0))
    }
    pub(crate) fn roll(&self, s: &mut Skeleton, k: usize, by: f32) {
        let b = self.arms[k].b.upper;
        let n = self.n[b];
        s.set_world_rot(b, (s.world_rot[b] * n.inverse() * Quat::from_rotation_y(by) * n).normalize());
    }

    fn shoulder(&self, s: &mut Skeleton, k: usize, chest: Quat, up: f32, reach: f32) {
        let sg = if k == 0 { -1.0 } else { 1.0 };
        if let Some(b) = self.arms[k].b.shoulder {
            self.turn(s, b, chest * Quat::from_rotation_z(sg * deg(up)) * Quat::from_rotation_y(-sg * deg(reach)));
        }
    }
    /// Upper arm and forearm, metres.
    fn arm_long(&self, s: &Skeleton, k: usize) -> (f32, f32) {
        let b = &self.arms[k].b;
        let elbow = s.world_pos(b.fore);
        ((elbow - s.world_pos(b.upper)).length(), (s.world_pos(b.hand) - elbow).length())
    }

    /// An arm by its angles. `held`: how much goals have of its hand. Answers (upper arm with all of its turn, forearm with none of its
    /// own, hand).
    fn arm_by(&self, s: &mut Skeleton, k: usize, a: &Arm, held: f32, chest: Quat) -> (Quat, Quat, Quat) {
        let r = &self.arms[k];
        let sg = if k == 0 { -1.0 } else { 1.0 };
        // With the arms hanging straight down a broad hip can swallow the
        // wrist. Clear the measured sides in a relaxed stance. Fade the
        // correction out as the arm swings forward, crosses the torso or
        // reaches a hand target, so deliberate poses keep their angles.
        let relaxed = (1. - a.fwd.abs() / 32. - a.elbow.abs() / 65. - (-a.side).max(0.) / 12.).clamp(0., 1.) * (1. - held.clamp(0., 1.));
        let side = a.side + (self.arm_clearance - a.side.max(0.)).max(0.) * relaxed;
        let swung = Quat::from_scaled_axis(Vec3::new(-deg(a.fwd), 0.0, sg * deg(side)));
        // The arm keeps the direction asked for; the shoulder only carries it.
        let (up, ahead) = raised(swung * -Vec3::Y);
        self.shoulder(s, k, chest, a.shrug + up, a.reach + ahead);
        let posed = swung * Quat::from_rotation_y(-sg * deg(a.twist));
        let more = back_in(posed * -Vec3::Y, turned_in(sg, posed * -Vec3::Y, posed * -Vec3::Z));
        let d_up = chest * posed * Quat::from_rotation_y(-sg * deg(more));
        self.upper_arm(s, k, chest, d_up);
        let d_el = d_up * Quat::from_rotation_x(-deg(a.elbow));
        let fore = d_el * Quat::from_rotation_y(-sg * deg(a.forearm) * 0.5);
        self.turn(s, r.b.fore, fore);
        let bend = Quat::from_rotation_z(-sg * deg(a.wrist)) * Quat::from_rotation_x(-deg(a.wrist_side));
        let d_hand = d_el * Quat::from_rotation_y(-sg * deg(a.forearm)) * bend;
        self.turn(s, r.b.hand, d_hand);
        (d_up, d_el, d_hand)
    }

    #[allow(clippy::too_many_arguments)]
    fn arm(&self, s: &mut Skeleton, k: usize, a: &Arm, h: &Hand, space: Space, over: &[Over], held: &HeldBy) {
        let r = &self.arms[k];
        let sg = if k == 0 { -1.0 } else { 1.0 };
        let chest = held.chest;
        let (mut d_up, d_el, mut d_hand) = self.arm_by(s, k, a, h.hold, chest);
        if h.hold > 0.0 {
            // Each against the one before it, the upper arm with all of its turn: between two arms these go the short way, and the
            // hand the way a forearm turns.
            let linked = |up: Quat, el: Quat, hand: Quat| ([chest.inverse() * up, up.inverse() * el], Wrist::of(el.inverse() * hand, sg, 0.0));
            let (posed, carried) = (linked(d_up, d_el, d_hand), r.b.shoulder.map(|b| s.local_rot[b]));
            let el;
            (d_up, el, d_hand) = self.reach_for(s, k, a, h, space, d_hand, held);
            if h.hold < 1.0 {
                let there = linked(d_up, el, d_hand);
                let (up, el) = (swung(posed.0[0], there.0[0], h.hold), posed.0[1].slerp(there.0[1], h.hold).normalize());
                let wrist = posed.1.mix(there.1, h.hold);
                if let (Some(b), Some(q)) = (r.b.shoulder, carried) {
                    s.local_rot[b] = q.slerp(s.local_rot[b], h.hold).normalize();
                    s.update_from(b);
                }
                d_up = chest * up;
                let el = d_up * el;
                d_hand = (el * wrist.quat(sg)).normalize();
                self.upper_arm(s, k, chest, d_up);
                self.turn(s, r.b.fore, el * Quat::from_rotation_y(-sg * deg(wrist.turn) * 0.5));
                self.turn(s, r.b.hand, d_hand);
            }
        }
        for o in over.iter().filter(|o| o.hand == k && o.hold > 0.0) {
            (d_up, d_hand) = self.arm_over(s, k, a, o, (d_up, d_hand), held);
        }
        // (On the way between two arms the elbow is somewhere else than in either: no hand is wrung there.)
        if let Some(q) = self.unwrung(s, k) {
            d_hand = q;
        }
        self.fingers(s, r, sg, &a.fingers, d_hand);
    }

    /// From however the arm is some of the way to something else, `o.hold` of it: the hand goes round the shoulder, the elbow is a
    /// hinge and what the forearm turns is counted, so that between any two arms there is one way and no sudden other one.
    fn arm_over(&self, s: &mut Skeleton, k: usize, a: &Arm, o: &Over, from: (Quat, Quat), held: &HeldBy) -> (Quat, Quat) {
        let r = &self.arms[k];
        let sg = if k == 0 { -1.0 } else { 1.0 };
        let chest = held.chest;
        // An arm as: which way the wrist is from the shoulder and how far, the way the elbow points, the hand on the forearm as a
        // turn about it and the rest.
        let told = |s: &Skeleton, up: Quat, hand: Quat| {
            let (p0, p1, p2) = (s.world_pos(r.b.upper), s.world_pos(r.b.fore), s.world_pos(r.b.hand));
            let on = hinged(up, p2 - p1).inverse() * hand;
            let on = if on.w < 0.0 { -on } else { on };
            // (Palm down farther than palm up, as arms are made: from -150 to 210 degrees.)
            let turn = 2.0 * on.y.atan2(on.w) * -sg;
            let turn = -sg * (turn - std::f32::consts::TAU * ((turn - deg(30.0)) / std::f32::consts::TAU).round());
            ((p2 - p0).normalize_or(-Vec3::Y), (p2 - p0).length(), up * -Vec3::Z, turn, (Quat::from_rotation_y(-turn) * on).normalize())
        };
        let carried = r.b.shoulder.map(|b| s.local_rot[b]);
        let was = told(s, from.0, from.1);
        let mut to = match &o.goal {
            Reach::Like(arm) => {
                let (up, _, hand) = self.arm_by(s, k, arm, 1.0, chest);
                told(s, up, hand)
            }
            Reach::To(space, h) => {
                let (up, _, hand) = self.reach_for(s, k, a, h, *space, from.1, held);
                told(s, up, hand)
            }
        };
        if matches!(&o.goal, Reach::To(_, h) if h.turn <= 0.0) {
            // Taken by the wrist: the hand hangs on the forearm as the arm's angles say.
            to.3 = -sg * deg(a.forearm);
            to.4 = Quat::from_rotation_z(-sg * deg(a.wrist)) * Quat::from_rotation_x(-deg(a.wrist_side));
        }
        let x = o.hold.min(1.0);
        if let (Some(b), Some(q)) = (r.b.shoulder, carried) {
            s.local_rot[b] = q.slerp(s.local_rot[b], x).normalize();
            s.update_from(b);
        }
        let (l1, l2) = self.arm_long(s, k);
        // Between two that point apart it goes round the front.
        let apart = (1.0 - was.0.dot(to.0)) * 0.5;
        let front = chest * Vec3::new(sg * 0.4, 0.0, 0.9);
        let dir = (was.0.lerp(to.0, x) + front * apart * 4.0 * x * (1.0 - x)).normalize_or(front);
        let dist = (was.1 + (to.1 - was.1) * x).clamp(folded(l1, l2), (l1 + l2) * 0.998);
        let out = (1.0 - was.2.dot(to.2)) * 0.5;
        let hint = was.2.lerp(to.2, x) + chest * Vec3::new(sg * 0.8, -0.5, -0.2) * out * 4.0 * x * (1.0 - x);
        let side = (hint - dir * dir.dot(hint)).normalize_or(chest * -Vec3::Z);
        // (Where either of the two is all of it, it is as that has it.)
        let eased = self.elbow_for(k, chest, (l1, l2, dist), dir, side, chest, 0.0);
        let by = side.cross(eased).dot(dir).atan2(side.dot(eased));
        let side = Quat::from_axis_angle(dir, by * crate::anim::smooth(4.0 * x.min(1.0 - x))) * side;
        let at = elbow_at(l1, l2, dist, dir, side);
        let up = onto(-Vec3::Y, -Vec3::Z, at, side);
        self.upper_arm(s, k, chest, up);
        let el = hinged(up, dir * dist - at);
        let turn = was.3 + (to.3 - was.3) * x;
        self.turn(s, r.b.fore, el * Quat::from_rotation_y(turn * 0.5));
        let hand = (el * Quat::from_rotation_y(turn) * was.4.slerp(to.4, x)).normalize();
        self.turn(s, r.b.hand, hand);
        (up, hand)
    }

    /// The upper arm where `d` has it, its bone with a part only of the turn about itself.
    fn upper_arm(&self, s: &mut Skeleton, k: usize, chest: Quat, d: Quat) {
        self.turn(s, self.arms[k].b.upper, self.upper_arm_turn(k, chest, d));
    }

    fn fingers(&self, s: &mut Skeleton, r: &ArmRig, sg: f32, f: &Fingers, d_hand: Quat) {
        let palm = Vec3::X * -sg;
        for (i, c) in [f.thumb, f.index, f.middle, f.ring, f.little].into_iter().enumerate() {
            let dir = r.finger_dir[i];
            let mut d = d_hand;
            if i == 0 && c < -0.2 {
                // Held up it stands off the fist, wherever it lies at rest.
                let up = (Vec3::Z - Vec3::Y * 0.3 - palm * 0.1).normalize();
                d *= Quat::IDENTITY.slerp(Quat::from_rotation_arc(dir, up), ((-c - 0.2) * 10.0).min(1.0));
            }
            for (j, &b) in r.b.fingers[i].iter().enumerate() {
                if i == 0 {
                    // Across the palm, toward the little finger.
                    let axis = dir.cross((palm * 0.75 - Vec3::Z * 0.65).normalize()).normalize_or(Vec3::Y);
                    d *= Quat::from_axis_angle(axis, deg([26.0, 38.0, 52.0][j] * c.max(-0.2)));
                    if j == 0 {
                        d *= Quat::from_rotation_x(-deg(f.spread * 14.0));
                    }
                } else {
                    let axis = dir.cross(palm).normalize_or(Vec3::Z);
                    if j == 0 {
                        let fan = [0.0, -9.0, -2.0, 5.0, 12.0][i] * f.spread;
                        d *= Quat::from_rotation_x(deg(fan));
                    }
                    d *= Quat::from_axis_angle(axis, deg([72.0, 92.0, 62.0][j] * c));
                }
                self.turn(s, b, d);
            }
        }
    }

    fn leg(&self, s: &mut Skeleton, k: usize, l: &Leg, f: &Foot, pelvis: Quat) {
        let r = &self.legs[k];
        let sg = if k == 0 { -1.0 } else { 1.0 };
        let swing = Vec3::new(-deg(l.fwd), 0.0, sg * deg(l.side));
        let d_th = pelvis * Quat::from_scaled_axis(swing) * Quat::from_rotation_y(sg * deg(l.out));
        self.turn(s, r.b.thigh, d_th);
        let d_sh = d_th * Quat::from_rotation_x(deg(l.knee));
        self.turn(s, r.b.shin, d_sh);
        self.turn(s, r.b.foot, d_sh * Quat::from_rotation_x(-deg(l.foot)));
        if f.hold <= 0.0 {
            return;
        }
        let bones = [Some(r.b.thigh), Some(r.b.shin), Some(r.b.foot), r.b.toes];
        let fk = bones.map(|b| b.map(|b| s.local_rot[b]));
        // A longer foot tips further at the ankle for the same heel: it stops where an ankle does.
        let mut f = *f;
        f.roll += self.heel_up(s, k, &f);
        const EASY: f32 = 62.0;
        const MOST: f32 = 75.5;
        // (Between one that is too much and one that is not.)
        let (mut much, mut fine, mut limit) = (None, None, EASY);
        for _ in 0..5 {
            self.stand_on(s, k, &f, pelvis);
            let part = |b: usize| s.world_rot[b] * self.n[b].inverse();
            let bent = part(r.b.shin).angle_between(part(r.b.foot)).to_degrees();
            if much.is_none() && bent > EASY {
                limit = EASY + (MOST - EASY) * (1.0 - (-(bent - EASY) / (MOST - EASY)).exp());
            }
            let over = bent - limit;
            if much.is_none() && over <= 0.0 || f.roll <= 0.0 && over > 0.0 || over.abs() < 0.05 {
                break;
            }
            if over > 0.0 { much = Some((f.roll, over)) } else { fine = Some((f.roll, over)) }
            f.roll = match (much, fine) {
                (Some((a, x)), Some((b, y))) => b + (a - b) * (y / (y - x)),
                _ => (f.roll - over).max(0.0),
            };
        }
        if f.hold < 1.0 {
            for (b, q) in bones.into_iter().zip(fk) {
                if let (Some(b), Some(q)) = (b, q) {
                    s.local_rot[b] = q.slerp(s.local_rot[b], f.hold).normalize();
                }
            }
            s.update_from(r.b.thigh);
        }
    }

    /// How much more the heel must rise for the leg to reach a foot that stands: a knee is never pulled straight.
    fn heel_up(&self, s: &Skeleton, k: usize, f: &Foot) -> f32 {
        // (On its heel it cannot; coming down from there it begins to, and not all at once.)
        let on_ground = (1.0 - crate::anim::smooth((f.pos.y - 0.004) / 0.07)) * crate::anim::smooth(1.0 + f.roll / 8.0);
        if on_ground <= 0.0 {
            return 0.0;
        }
        let (b, r, u) = (&self.body, &self.legs[k], self.unit);
        let p0 = s.world_pos(r.b.thigh);
        let leg = (s.world_pos(r.b.shin) - p0).length() + (s.world_pos(r.b.foot) - s.world_pos(r.b.shin)).length();
        let yaw = Quat::from_rotation_y(deg(f.yaw));
        let reach = |roll: f32| {
            let pivot = Vec3::Z * b.ball;
            (f.pos * u + yaw * ((pivot + Quat::from_rotation_x(deg(roll)) * (Vec3::Y * b.ankle - pivot)) * u) - p0).length() / leg
        };
        const EASY: f32 = 0.991;
        const GIVES: f32 = 0.007;
        let is = reach(f.roll);
        if is <= EASY {
            return 0.0;
        }
        // (Up to where the ankle is nearest to the hip: beyond it, or with the hips on the heel's side, more brings the leg nothing.)
        let hip = yaw.inverse() * (p0 / u - f.pos) - Vec3::Z * b.ball;
        let nearest = hip.z.atan2(hip.y).to_degrees() + b.ball.atan2(b.ankle).to_degrees() - f.roll;
        let want = EASY + GIVES * (1.0 - (-(is - EASY) / GIVES).exp());
        let most = nearest.min(62.0 - f.roll).max(0.0);
        // (The nearer that is to all a heel can do, the slower it goes on: it never gets there with a jerk.)
        let least = reach(f.roll + most);
        let want = least + 0.5 * (want - least + ((want - least).powi(2) + 0.012 * 0.012).sqrt());
        let (mut low, mut high) = (0.0, most);
        for _ in 0..12 {
            let mid = (low + high) * 0.5;
            if reach(f.roll + mid) > want { low = mid } else { high = mid }
        }
        high * on_ground
    }

    /// How far the hips are too high for leg `k` to have its foot where the frame wants it with `most` of its length, hip heights.
    pub(crate) fn too_high(&self, f: &Frame, k: usize, most: f32) -> f32 {
        let (b, t) = (&self.body, &f.feet[k]);
        let (hips, joint_r) = self.hips_and_joint();
        let mut out = joint_r - hips;
        out.x *= if k == 0 { -1.0 } else { 1.0 };
        let hip = f.root.pos + f.root.rot() * (hips + f.pose.hips + joint(f.pose.pelvis) * out);
        let pivot = if t.roll >= 0.0 { Vec3::Z * b.ball } else { Vec3::Z * -b.heel };
        let ankle = t.pos + Quat::from_rotation_y(deg(t.yaw)) * (pivot + Quat::from_rotation_x(deg(t.roll)) * (Vec3::Y * b.ankle - pivot));
        let leg = (b.thigh + b.shin) * most;
        // (Farther than that it takes a step, and does not go down on its knees.)
        let flat = soft_limit(((hip - ankle) * Vec3::new(1.0, 0.0, 1.0)).length(), leg * 0.62);
        hip.y - ankle.y - (leg * leg - flat * flat).sqrt()
    }

    /// The leg so that its foot is where the goal says.
    fn stand_on(&self, s: &mut Skeleton, k: usize, f: &Foot, pelvis: Quat) {
        let r = &self.legs[k];
        let sg = if k == 0 { -1.0 } else { 1.0 };
        let u = self.unit;
        let yaw = Quat::from_rotation_y(deg(f.yaw));
        let lay = Quat::from_rotation_x(deg(f.roll)) * Quat::from_rotation_z(-sg * deg(f.bank));
        let b = &self.body;
        let pivot = if f.roll >= 0.0 { Vec3::Z * b.ball } else { Vec3::Z * -b.heel };
        let ankle = f.pos * u + yaw * ((pivot + lay * (Vec3::Y * b.ankle - pivot)) * u);
        let d_foot = yaw * lay;

        let p0 = s.world_pos(r.b.thigh);
        let (l1, l2) = ((s.world_pos(r.b.shin) - p0).length(), (s.world_pos(r.b.foot) - s.world_pos(r.b.shin)).length());
        let to = ankle - p0;
        // A leg that is asked to go farther than it reaches comes to its end softly, instead of locking and snapping loose. (What a foot
        // then hangs over the ground is less than anybody sees.)
        let (all, far) = (l1 + l2, to.length());
        const EASY: f32 = 0.984;
        const GIVES: f32 = 0.014;
        let e = far / all;
        let far = if e > EASY { all * (EASY + GIVES * (1.0 - (-(e - EASY) / GIVES).exp())) } else { far };
        let dist = far.clamp((l1 - l2).abs() + 1e-3, all * 0.9998);
        let dir = to.normalize_or(-Vec3::Y);
        // The knee points between where the toes and where the hips look.
        let ahead = (yaw * Quat::from_rotation_y(sg * deg(f.knee_out)) * Vec3::Z) * 0.65 + (pelvis * Vec3::Z) * 0.35;
        // A leg reaching the way the toes point (sitting, tucked in the air) has no knee direction left in that: then up.
        let ahead = ahead + pelvis * Vec3::Y * crate::anim::smooth(crate::anim::remap(dir.dot(ahead.normalize_or(Vec3::Z)), 0.6, 0.9, 0.0, 1.0));
        let front = (ahead - dir * dir.dot(ahead)).normalize_or(pelvis * Vec3::Z);
        let along = (l1 * l1 - l2 * l2 + dist * dist) / (2.0 * dist);
        let off = (l1 * l1 - along * along).max(0.0).sqrt();
        let knee = p0 + dir * along + front * off;
        self.turn(s, r.b.thigh, onto(r.d_thigh, Vec3::Z, knee - p0, front));
        self.turn(s, r.b.shin, onto(r.d_shin, Vec3::Z, p0 + dir * dist - knee, front));
        self.turn(s, r.b.foot, d_foot);
        if let Some(t) = r.b.toes
            && f.roll > 0.0
        {
            // The toes stay on the ground while the heel rises.
            let flat = yaw * Quat::from_rotation_z(-sg * deg(f.bank));
            self.turn(s, t, d_foot.slerp(flat, 0.15 + 0.85 * r.toes_bend));
        }
    }

    fn look_at(&self, s: &Skeleton, f: &Frame) -> Want {
        let l = &f.look;
        let p = &f.pose;
        let trunk = p.pelvis.yaw + p.spine.yaw + p.chest.yaw + p.upper_chest.yaw;
        let base = s.world_rot[0];
        let from = s.world_pos(self.hips) + base * (self.eye_mid - self.rest_world[self.hips]);
        let v = base.inverse() * (l.at * self.unit - from);
        let yaw = v.x.atan2(v.z).to_degrees();
        let pitch = -v.y.atan2(v.x.hypot(v.z)).to_degrees();
        // Behind it, the head gives up smoothly instead of jumping from one side to the other.
        let give = crate::anim::remap(yaw.abs(), 120.0, 175.0, 1.0, 0.0);
        Want {
            at: glam::Vec2::new(soft_limit(yaw * give - trunk, 88.0), soft_limit(pitch, 45.0)),
            head: l.head.clamp(0.0, 1.0),
            body: l.body.clamp(0.0, 1.0),
            facing: f.root.yaw + trunk,
        }
    }

    fn eyes(&self, s: &mut Skeleton, f: &Frame, head: Quat) -> Vec<Shaped> {
        let mut out = vec![];
        let l = &f.look;
        if l.eyes <= 0.0 {
            return out;
        }
        let mid = s.world[self.head].transform_point3(s_local(self, self.eye_mid));
        let v = head.inverse() * (l.at * self.unit - mid);
        let yaw = v.x.atan2(v.z.max(0.02 * self.unit)).to_degrees();
        let pitch = v.y.atan2(v.x.hypot(v.z)).to_degrees();
        let [up, down, left, right] = self.eye_reach;
        let ahead = soft_limit(yaw, if yaw > 0.0 { right } else { left } * 0.85) * l.eyes;
        let pitch = soft_limit(pitch, if pitch > 0.0 { up } else { down } * 0.8) * l.eyes;
        // Crossed, each goes to the other's side, as far as it is still seen to be an eye.
        let inward = [(right * 1.3).clamp(14.0, 34.0), -(left * 1.3).clamp(14.0, 34.0)];
        self.eyes_to(s, inward.map(|i| ahead + (i - ahead) * l.cross.clamp(0.0, 1.0)), pitch, &mut out);
        out
    }

    /// The eyes turned in their sockets, degrees: left and right one to its own right, both up. The lids follow.
    pub(crate) fn eyes_to(&self, s: &mut Skeleton, yaw: [f32; 2], pitch: f32, out: &mut Vec<Shaped>) {
        let e = &self.look;
        let [up, down, left, right] = self.eye_reach;
        for (k, b) in self.eyes.iter().enumerate() {
            let Some(b) = *b else { continue };
            let yaw = yaw[k];
            let of = |p: &(Quat, Quat)| if k == 0 { p.0 } else { p.1 };
            let st = of(&e.straight);
            let part = |to: Quat, share: f32| Quat::IDENTITY.slerp(st.inverse() * to, share.clamp(0.0, 1.35));
            let h = if yaw > 0.0 { part(of(&e.right), yaw / right.max(1.0)) } else { part(of(&e.left), -yaw / left.max(1.0)) };
            let v = if pitch > 0.0 { part(of(&e.up), pitch / up.max(1.0)) } else { part(of(&e.down), -pitch / down.max(1.0)) };
            s.local_rot[b] = (st * h * v).normalize();
            s.update_from(b);
        }
        // The lids follow the eyes.
        if let Some(i) = self.faces.lids[1].filter(|_| pitch > 0.5) {
            out.push((i, (pitch / up.max(1.0)).min(1.0)));
        }
        if let Some(i) = self.faces.lids[2].filter(|_| pitch < -0.5) {
            out.push((i, (-pitch / down.max(1.0)).min(1.0)));
        }
    }

    /// The ears by their bones, about the head's own axes.
    fn ears_to(&self, s: &mut Skeleton, f: &crate::pose::Face) {
        let head = s.world_rot[self.head] * self.n[self.head].inverse();
        for (k, [back, down, up]) in [[f.ear_back_l, f.ear_down_l, f.ear_up_l], [f.ear_back_r, f.ear_down_r, f.ear_up_r]].into_iter().enumerate() {
            let Some(b) = self.ear_turns[k] else { continue };
            s.local_rot[b] = s.rest_rot[b];
            s.update_from(b);
            let [back, down, up] = [back, down, up].map(|v| v.clamp(0.0, 1.0));
            let out = if k == 0 { 1.0 } else { -1.0 };
            let turn = Quat::from_rotation_z(deg(out * (38.0 * down - 7.0 * up))) * Quat::from_rotation_x(deg(9.0 * up - 36.0 * back - 10.0 * down));
            s.set_world_rot(b, head * turn * head.inverse() * s.world_rot[b]);
        }
    }

    /// The mouth opened by the jaw's bone, 0 to 1.
    pub(crate) fn jaw_to(&self, s: &mut Skeleton, open: f32) {
        const OPEN: f32 = 13.0;
        let Some(b) = self.jaw else { return };
        s.local_rot[b] = s.rest_rot[b];
        s.update_from(b);
        if open > 0.0 {
            let across = s.world_rot[self.head] * self.n[self.head].inverse() * Vec3::X;
            s.set_world_rot(b, Quat::from_axis_angle(across.normalize_or(Vec3::X), deg(OPEN * open.min(1.0))) * s.world_rot[b]);
        }
    }

    /// Place and turn (character's axes) of a part, in metres, world.
    pub fn part(&self, s: &Skeleton, p: Part) -> (Vec3, Quat) {
        use Part::*;
        let of = |b: usize| (s.world_pos(b), s.world_rot[b] * self.n[b].inverse());
        let trunk = |k: usize| self.trunk[k.min(self.trunk.len() - 1)].0;
        let at_head = |v: Vec3| (s.world[self.head].transform_point3(s_local(self, v)), of(self.head).1);
        let tail = |k: f32| self.tails.first().map_or_else(|| of(self.hips), |t| of(t[((t.len() - 1) as f32 * k).round() as usize]));
        let palm = |k: usize| {
            let (p, q) = of(self.arms[k].b.hand);
            (p + q * self.arms[k].palm * (s.local_scale[0].x / self.scale.x), q)
        };
        let ball = |k: usize| {
            let (p, q) = of(self.legs[k].b.foot);
            (p + q * (Vec3::new(0.0, -self.body.ankle, self.body.ball) * self.unit), q)
        };
        let finger = |k: usize| self.arms[k].b.fingers[1].last().map_or_else(|| palm(k), |&b| of(b));
        match p {
            Root => (s.world_pos(0) * Vec3::new(1.0, 0.0, 1.0), s.world_rot[0]),
            Hips => of(self.hips),
            Spine => of(trunk(1)),
            Chest => of(trunk(2)),
            UpperChest | Clothes => of(self.chest),
            Neck => of(self.neck.unwrap_or(self.head)),
            Head => of(self.head),
            EyeL => self.eyes[0].map_or_else(|| at_head(self.eye_mid), of),
            EyeR => self.eyes[1].map_or_else(|| at_head(self.eye_mid), of),
            Mouth => at_head(self.mouth),
            ShoulderL => of(self.arms[0].b.shoulder.unwrap_or(self.arms[0].b.upper)),
            ShoulderR => of(self.arms[1].b.shoulder.unwrap_or(self.arms[1].b.upper)),
            UpperArmL => of(self.arms[0].b.upper),
            UpperArmR => of(self.arms[1].b.upper),
            ForearmL => of(self.arms[0].b.fore),
            ForearmR => of(self.arms[1].b.fore),
            HandL => palm(0),
            HandR => palm(1),
            IndexTipL => finger(0),
            IndexTipR => finger(1),
            ThighL => of(self.legs[0].b.thigh),
            ThighR => of(self.legs[1].b.thigh),
            ShinL => of(self.legs[0].b.shin),
            ShinR => of(self.legs[1].b.shin),
            FootL => of(self.legs[0].b.foot),
            FootR => of(self.legs[1].b.foot),
            BallL => ball(0),
            BallR => ball(1),
            TailBase => tail(0.0),
            TailMid => tail(0.5),
            TailTip => tail(1.0),
            EarTipL => self.ears[0].map_or_else(|| of(self.head), of),
            EarTipR => self.ears[1].map_or_else(|| of(self.head), of),
        }
    }

    /// How far an upper arm is turned about itself against its shoulder, degrees: what its skin has to take.
    pub fn arm_twist(&self, s: &Skeleton, k: usize) -> f32 {
        let chest = self.part(s, Part::UpperChest).1;
        self.arms[k].turned(chest.inverse() * self.part(s, if k == 0 { Part::UpperArmL } else { Part::UpperArmR }).1).1
    }

    /// How an elbow is folded now.
    pub fn elbow(&self, s: &Skeleton, k: usize) -> Elbow {
        let b = &self.arms[k].b;
        let [p0, p1, p2] = [b.upper, b.fore, b.hand].map(|b| s.world_pos(b));
        let up = s.world_rot[b.upper] * self.n[b.upper].inverse();
        let on = up.inverse() * (p2 - p1).normalize_or(-Vec3::Y);
        let chest = self.part(s, Part::UpperChest).1.inverse();
        let (arm, fore) = (chest * (p1 - p0), chest * (p2 - p1));
        let bend = arm.angle_between(fore).to_degrees();
        let turn = if bend > 20.0 { turned_in(if k == 0 { -1.0 } else { 1.0 }, arm, -fore) } else { 0.0 };
        let (x, most) = from_middle(arm, turn);
        Elbow { bend, beside: on.x.abs().min(1.0).asin().to_degrees(), back: (-on.z).clamp(0.0, 1.0).asin().to_degrees(), turn, past: (x.abs() - most).max(0.0) }
    }

    /// (ankle bone, sole's lowest point) of a foot, for checks: world metres.
    pub fn sole(&self, s: &Skeleton, k: usize) -> [Vec3; 2] {
        let (p, q) = self.part(s, if k == 0 { Part::FootL } else { Part::FootR });
        let b = &self.body;
        [p + q * (Vec3::new(0.0, -b.ankle, b.ball) * self.unit), p + q * (Vec3::new(0.0, -b.ankle, -b.heel) * self.unit)]
    }

    /// The bend of each limb's middle joint, degrees: elbows and knees, for checks.
    pub fn bends(&self, s: &Skeleton) -> [f32; 4] {
        let ang = |a: usize, b: usize, c: usize| (s.world_pos(b) - s.world_pos(a)).angle_between(s.world_pos(c) - s.world_pos(b)).to_degrees();
        let (a, l) = (&self.arms, &self.legs);
        [
            ang(a[0].b.upper, a[0].b.fore, a[0].b.hand),
            ang(a[1].b.upper, a[1].b.fore, a[1].b.hand),
            ang(l[0].b.thigh, l[0].b.shin, l[0].b.foot),
            ang(l[1].b.thigh, l[1].b.shin, l[1].b.foot),
        ]
    }
}

/// The view point its maker chose, where it is one: about the head.
fn seen_from(c: &Character, m: &crate::measure::Measured, head: usize) -> Vec3 {
    let v = c.view_position - Vec3::Y * m.floor;
    let near = v.is_finite() && v.y > m.at[head].y - 0.1 * m.unit && v.distance(m.eye_mid) < 0.35 * m.unit;
    if near { v } else { m.eye_mid }
}

/// A point of the resting avatar, in the head bone's space.
fn s_local(r: &Rig, p: Vec3) -> Vec3 {
    r.n[r.head].inverse() * (p - r.rest_world[r.head])
}

/// The descriptor's eye look; for an avatar without one, eyes that turn a little in their sockets.
fn eye_look(c: &Character, s: &Skeleton, b: &Bones) -> EyeLook {
    if let Some(e) = &c.eye_look
        && b.eyes == [e.left_eye, e.right_eye]
    {
        return e.clone();
    }
    let of = |turn: Quat| {
        let one = |k: usize| {
            b.eyes[k].map_or(Quat::IDENTITY, |b| {
                let p = s.parent(b).map_or(Quat::IDENTITY, |p| s.world_rot[p]);
                (p.inverse() * turn * s.world_rot[b]).normalize()
            })
        };
        (one(0), one(1))
    };
    let (y, x) = (Quat::from_rotation_y, Quat::from_rotation_x);
    EyeLook {
        left_eye: b.eyes[0],
        right_eye: b.eyes[1],
        straight: of(Quat::IDENTITY),
        up: of(x(deg(-7.0))),
        down: of(x(deg(8.0))),
        left: of(y(deg(-11.0))),
        right: of(y(deg(11.0))),
    }
}
