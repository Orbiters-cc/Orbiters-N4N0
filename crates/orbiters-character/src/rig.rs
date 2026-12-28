//! From a pose by meaning to this avatar's bones: roles, neutral stand, two-bone IK, look-at, face.
use crate::face::Faces;
use crate::format::{Character, EyeLook, ShapeAt};
use crate::frame::{Foot, Frame, Hand, Root, Space};
use crate::measure::{ArmBones, Body, Bones, LegBones, Missing, measure, toes_bend, upright};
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
    arms: [ArmRig; 2],
    arm_clearance: f32,
    legs: [LegRig; 2],
    pub tails: Vec<Vec<usize>>,
    ears: [Option<usize>; 2],
    /// Bones the humanoid map moves: no PhysBone takes them.
    pub human: Vec<bool>,
    /// Neutral world rotation of every bone.
    n: Vec<Quat>,
    rest_world: Vec<Vec3>,
    eye_mid: Vec3,
    mouth: Vec3,
    pub faces: Faces,
    look: EyeLook,
    /// How far the eyes go up, down, left and right, degrees.
    eye_reach: [f32; 4],
}

/// A blend shape and its weight at this moment.
pub type Shaped = (ShapeAt, f32);

/// Turns basis (a, b) into basis (c, d): a onto c exactly, b as near d as that allows.
fn onto(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> Quat {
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

impl Rig {
    /// The avatar's own skeleton, upright at the origin, and how it is moved.
    pub fn new(c: &Character) -> Result<(Self, Skeleton), Missing> {
        let s = upright(c);
        let bones = Bones::find(c, &s)?;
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
            arms[k] = ArmRig { b: b.clone(), finger_dir, palm };
        }
        let m = measure(c, &s, &bones, arms[0].palm.length())?;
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
        let rig = Self {
            unit,
            body: m.body,
            floor: m.floor,
            scale: s.rest_scale[0],
            hips: bones.hips,
            chest: bones.trunk[bones.trunk.len() - 1].0,
            trunk: bones.trunk,
            head: bones.head,
            neck: bones.neck,
            eyes: bones.eyes,
            arms,
            arm_clearance: m.arm_clearance,
            legs,
            tails: bones.tails,
            ears: bones.ears,
            human,
            n,
            rest_world: w,
            eye_mid: m.eye_mid,
            mouth: m.mouth,
            faces: Faces::find(c),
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

    fn turn(&self, s: &mut Skeleton, bone: usize, d: Quat) {
        s.set_world_rot(bone, d * self.n[bone]);
    }

    /// Writes the frame's pose into the skeleton. Answers the shape weights the eyes add to the lids.
    pub fn apply(&self, s: &mut Skeleton, f: &Frame) -> Vec<Shaped> {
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
        let look = self.look_angles(s, f);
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
        if let Some(n) = self.neck {
            dh *= joint(p.neck + look.head * 0.4);
            self.turn(s, n, dh);
            dh *= joint(p.head + look.head * 0.6);
        } else {
            dh *= joint(p.neck + p.head + look.head);
        }
        self.turn(s, self.head, dh);
        let lids = self.eyes(s, f, dh);

        // Tail, before the PhysBones take over.
        for tail in &self.tails {
            let mut dt = base * joint(p.pelvis);
            let n = tail.len();
            // A long straight bind tail already points straight back. A lift
            // authored on a hanging tail would otherwise curl through the
            // head. Spend the first part of the lift reaching horizontal.
            let span = self.rest_world[tail[n - 1]] - self.rest_world[tail[0]];
            let angle = (-span.y).atan2(-span.z).to_degrees();
            let straight = (-span.z / self.unit - 0.25).clamp(0., 0.5) * (1. - angle.abs() / 40.).max(0.);
            let lift = p.tail.lift - straight * p.tail.lift.max(0.);
            for (i, &b) in tail.iter().enumerate() {
                let along = i as f32 / (n.max(2) - 1) as f32;
                let at = along * 7.0;
                let (i0, fr) = (at.floor() as usize, at.fract());
                let a = p.tail.parts[i0.min(7)];
                let c = p.tail.parts[(i0 + 1).min(7)];
                let share = 8.0 / n as f32;
                let (mut up, mut right) = ((a[0] + (c[0] - a[0]) * fr) * share, (a[1] + (c[1] - a[1]) * fr) * share);
                up += p.tail.curl / n as f32;
                right += p.tail.sway / n as f32;
                if i == 0 {
                    up += lift;
                    right += p.tail.side;
                }
                dt *= Quat::from_rotation_y(-deg(right)) * Quat::from_rotation_x(deg(up));
                self.turn(s, b, dt);
            }
        }

        for k in 0..2 {
            let (arm, leg) = if k == 0 { (&p.arm_l, &p.leg_l) } else { (&p.arm_r, &p.leg_r) };
            self.arm(s, k, arm, &f.hands[k], f.hand_space[k], d_chest, dh, base * joint(p.pelvis), r);
            self.leg(s, k, leg, &f.feet[k], base * joint(p.pelvis));
        }
        lids
    }

    fn move_to(&self, s: &mut Skeleton, b: usize, world: Vec3) {
        let p = s.parent(b).map_or(glam::Mat4::IDENTITY, |p| s.world[p]);
        s.local_pos[b] = p.inverse().transform_point3(world);
        s.update_from(b);
    }

    #[allow(clippy::too_many_arguments)]
    fn arm(&self, s: &mut Skeleton, k: usize, a: &Arm, h: &Hand, space: Space, chest: Quat, head: Quat, pelvis: Quat, root: &Root) {
        let r = &self.arms[k];
        let sg = if k == 0 { -1.0 } else { 1.0 };
        // The arm keeps the direction asked for; the shoulder only carries it. It comes along as an arm rises.
        let lift_of = |deg_up: f32| crate::anim::remap(deg_up, 0.0, 170.0, -7.0, 24.0);
        // With the arms hanging straight down a broad hip can swallow the
        // wrist. Clear the measured sides in a relaxed stance. Fade the
        // correction out as the arm swings forward, crosses the torso or
        // reaches a hand target, so deliberate poses keep their angles.
        let relaxed = (1. - a.fwd.abs() / 32. - a.elbow.abs() / 65. - (-a.side).max(0.) / 12.).clamp(0., 1.) * (1. - h.hold.clamp(0., 1.));
        let side = a.side + (self.arm_clearance - a.side.max(0.)).max(0.) * relaxed;
        let swing = Vec3::new(-deg(a.fwd), 0.0, sg * deg(side));
        let shoulder = |s: &mut Skeleton, up: f32, reach: f32| {
            if let Some(b) = r.b.shoulder {
                self.turn(s, b, chest * Quat::from_rotation_z(sg * deg(up)) * Quat::from_rotation_y(-sg * deg(reach)));
            }
        };
        let ahead = crate::anim::remap(a.fwd, 0.0, 90.0, 0.0, 9.0);
        shoulder(s, a.shrug + lift_of(swing.length().to_degrees()), a.reach + ahead);
        let d_up = chest * Quat::from_scaled_axis(swing) * Quat::from_rotation_y(-sg * deg(a.twist));
        self.turn(s, r.b.upper, d_up);
        let d_el = d_up * Quat::from_rotation_x(-deg(a.elbow));
        self.turn(s, r.b.fore, d_el * Quat::from_rotation_y(-sg * deg(a.forearm) * 0.5));
        let bend = Quat::from_rotation_z(-sg * deg(a.wrist)) * Quat::from_rotation_x(-deg(a.wrist_side));
        let mut d_hand = d_el * Quat::from_rotation_y(-sg * deg(a.forearm)) * bend;
        self.turn(s, r.b.hand, d_hand);

        if h.hold > 0.0 {
            let u = self.unit * (1.0 + root.size);
            let fk = [r.b.shoulder, Some(r.b.upper), Some(r.b.fore), Some(r.b.hand)].map(|b| b.map(|b| s.local_rot[b]));
            let (o, q) = match space {
                Space::Stage => (Vec3::ZERO, Quat::IDENTITY),
                Space::Root => (root.pos * self.unit, root.rot()),
                Space::Hips => (s.world_pos(self.hips), pelvis),
                Space::Chest => (s.world_pos(self.chest), chest),
                Space::Head => (s.world_pos(self.head), head),
            };
            let goal = o + q * (h.pos * u);
            for _ in 0..3 {
                if h.turn > 0.0 {
                    let want = q * onto(-Vec3::Y, Vec3::X * -sg, h.fingers, h.palm);
                    d_hand = d_hand.slerp(want, h.turn.min(1.0)).normalize();
                }
                let wrist = goal - d_hand * r.palm * (1.0 + root.size);
                let rise = {
                    let to = chest.inverse() * (wrist - s.world_pos(r.b.upper));
                    to.normalize_or(-Vec3::Y).dot(-Vec3::Y).clamp(-1.0, 1.0).acos().to_degrees()
                };
                shoulder(s, a.shrug + lift_of(rise), a.reach + ahead);
                let p0 = s.world_pos(r.b.upper);
                let (l1, l2) = ((s.world_pos(r.b.fore) - p0).length(), (s.world_pos(r.b.hand) - s.world_pos(r.b.fore)).length());
                let to = wrist - p0;
                // No elbow folds further than 149 degrees: a hand wanted nearer stops there.
                let folded = (l1 * l1 + l2 * l2 - 2.0 * l1 * l2 * 0.857).max(0.0).sqrt();
                let dist = to.length().clamp(folded, (l1 + l2) * 0.998);
                let dir = to.normalize_or(-Vec3::Y);
                // The elbow falls down, back and a little out.
                let hint = chest * Vec3::new(sg * 0.45, -0.9, -0.55);
                let side = (hint - dir * dir.dot(hint)).normalize_or(chest * -Vec3::Z);
                let side = Quat::from_axis_angle(dir, sg * deg(h.elbow_out) * -1.0) * side;
                let along = (l1 * l1 - l2 * l2 + dist * dist) / (2.0 * dist);
                let off = (l1 * l1 - along * along).max(0.0).sqrt();
                let elbow = p0 + dir * along + side * off;
                let d_up = onto(-Vec3::Y, -Vec3::Z, elbow - p0, side);
                self.turn(s, r.b.upper, d_up);
                let d_fo = onto(-Vec3::Y, -Vec3::Z, p0 + dir * dist - elbow, side);
                if h.turn <= 0.0 {
                    d_hand = d_fo * Quat::from_rotation_y(-sg * deg(a.forearm)) * bend;
                } else {
                    let own = d_fo * Quat::from_rotation_y(-sg * deg(a.forearm)) * bend;
                    let want = q * onto(-Vec3::Y, Vec3::X * -sg, h.fingers, h.palm);
                    d_hand = own.slerp(want, h.turn.min(1.0)).normalize();
                }
                // The forearm takes half of the hand's twist.
                let rel = d_fo.inverse() * d_hand;
                let tw = Quat::from_xyzw(0.0, rel.y, 0.0, rel.w).normalize();
                let tw = if tw.w < 0.0 { -tw } else { tw };
                let fore = d_fo * Quat::IDENTITY.slerp(tw, 0.5);
                self.turn(s, r.b.fore, fore);
                self.turn(s, r.b.hand, d_hand);
            }
            // Nor does a wrist break: on another body than theirs a hand may not lie as flat.
            let fore = s.world_rot[r.b.fore] * self.n[r.b.fore].inverse();
            let bent = fore.angle_between(d_hand).to_degrees();
            if bent > 94.0 {
                d_hand = fore.slerp(d_hand, 94.0 / bent).normalize();
                self.turn(s, r.b.hand, d_hand);
            }
            if h.hold < 1.0 {
                for (b, q) in [r.b.shoulder, Some(r.b.upper), Some(r.b.fore), Some(r.b.hand)].into_iter().zip(fk) {
                    if let (Some(b), Some(q)) = (b, q) {
                        s.local_rot[b] = q.slerp(s.local_rot[b], h.hold).normalize();
                    }
                }
                s.update_from(r.b.shoulder.unwrap_or(r.b.upper));
                d_hand = s.world_rot[r.b.hand] * self.n[r.b.hand].inverse();
            }
        }
        self.fingers(s, r, sg, &a.fingers, d_hand);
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
        for _ in 0..4 {
            self.stand_on(s, k, &f, pelvis);
            let part = |b: usize| s.world_rot[b] * self.n[b].inverse();
            let over = part(r.b.shin).angle_between(part(r.b.foot)).to_degrees() - 74.5;
            if over <= 0.0 || f.roll <= 0.0 {
                break;
            }
            f.roll = (f.roll - over - 0.5).max(0.0);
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
        let dist = to.length().clamp((l1 - l2).abs() + 1e-3, (l1 + l2) * 0.9998);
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

    fn look_angles(&self, s: &Skeleton, f: &Frame) -> LookAngles {
        let l = &f.look;
        if l.head <= 0.0 && l.body <= 0.0 {
            return LookAngles::default();
        }
        let base = s.world_rot[0];
        let from = s.world_pos(self.hips) + base * (self.eye_mid - self.rest_world[self.hips]);
        let v = base.inverse() * (l.at * self.unit - from);
        let yaw = v.x.atan2(v.z).to_degrees();
        let pitch = -v.y.atan2(v.x.hypot(v.z)).to_degrees();
        // Behind it, the head gives up smoothly instead of jumping from one side to the other.
        let give = crate::anim::remap(yaw.abs(), 120.0, 175.0, 1.0, 0.0);
        let (yaw, pitch) = (soft_limit(yaw, 85.0) * give, soft_limit(pitch, 45.0));
        let h = l.head.clamp(0.0, 1.0);
        LookAngles { body: J { pitch: pitch * 0.25, yaw: yaw * 0.6, lean: 0.0 } * l.body, head: J { pitch: pitch * 0.8, yaw: yaw * 0.8, lean: yaw * 0.06 } * h }
    }

    fn eyes(&self, s: &mut Skeleton, f: &Frame, head: Quat) -> Vec<Shaped> {
        let mut out = vec![];
        let e = &self.look;
        let l = &f.look;
        if l.eyes <= 0.0 {
            return out;
        }
        let mid = s.world[self.head].transform_point3(s_local(self, self.eye_mid));
        let v = head.inverse() * (l.at * self.unit - mid);
        let yaw = v.x.atan2(v.z.max(0.02 * self.unit)).to_degrees();
        let pitch = v.y.atan2(v.x.hypot(v.z)).to_degrees();
        let [up, down, left, right] = self.eye_reach;
        let yaw = soft_limit(yaw, if yaw > 0.0 { right } else { left } * 0.85) * l.eyes;
        let pitch = soft_limit(pitch, if pitch > 0.0 { up } else { down } * 0.8) * l.eyes;
        for (k, b) in self.eyes.iter().enumerate() {
            let Some(b) = *b else { continue };
            let of = |p: &(Quat, Quat)| if k == 0 { p.0 } else { p.1 };
            let st = of(&e.straight);
            let part = |to: Quat, share: f32| Quat::IDENTITY.slerp(st.inverse() * to, share.clamp(0.0, 1.0));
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
        out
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
            UpperChest => of(self.chest),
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

/// A point of the resting avatar, in the head bone's space.
fn s_local(r: &Rig, p: Vec3) -> Vec3 {
    r.n[r.head].inverse() * (p - r.rest_world[r.head])
}

/// Follows x, then stops softly at ±max.
fn soft_limit(x: f32, max: f32) -> f32 {
    let k = max * 0.7;
    if x.abs() <= k { x } else { x.signum() * (k + (max - k) * (1.0 - (-(x.abs() - k) / (max - k)).exp())) }
}

#[derive(Default)]
struct LookAngles {
    body: J,
    head: J,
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
