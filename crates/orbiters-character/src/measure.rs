//! What any humanoid avatar is made of: which bone is what, its measures, its tail and ears. The project's humanoid map
//! says most of it; bone names are asked only for what it leaves out.
use crate::format::{Character, HumanBone};
use crate::skeleton::Skeleton;
use glam::{Mat4, Quat, Vec3};

/// Why an avatar cannot be put on its feet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// It has no hips, head, arm or leg bones that could be found.
    Hips,
    Head,
    Arms,
    Legs,
    /// Its hips are not above its feet as it lies in the scene.
    NotStanding(Lies),
    /// Nothing of it can be drawn.
    Mesh,
}

/// How an avatar lies that does not stand: for the log alone. Heights above its own origin, in centimetres.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lies {
    /// What of it is not as it is on who stands.
    pub why: &'static str,
    pub head: i32,
    pub hips: i32,
    pub thighs: [i32; 2],
    pub feet: [i32; 2],
    /// Where the ground was taken to be.
    pub floor: i32,
}

impl std::fmt::Display for Missing {
    /// For the log; what a person reads is the window's.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Hips => "it has no hips",
            Self::Head => "it has no head",
            Self::Arms => "it lacks an arm",
            Self::Legs => "it lacks a leg",
            Self::NotStanding(_) => "it does not stand on its feet",
            Self::Mesh => "it has no mesh",
        })
    }
}
impl std::error::Error for Missing {}

/// The avatar's measures in hip heights, standing neutral.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Body {
    /// Top of the head, without ears.
    pub height: f32,
    /// Top of all, ears too.
    pub top: f32,
    pub eyes: f32,
    pub shoulders: f32,
    /// Half the distance between the shoulder joints, and between the hip joints.
    pub shoulder_half: f32,
    pub hip_half: f32,
    /// Shoulder joint to palm.
    pub arm: f32,
    pub upper_arm: f32,
    pub forearm: f32,
    pub thigh: f32,
    pub shin: f32,
    /// Ankle above the sole; sole ahead of and behind the ankle; where the ball of the foot is.
    pub ankle: f32,
    pub toe: f32,
    pub heel: f32,
    pub ball: f32,
    pub foot_half: f32,
    pub tail: f32,
    /// Half the width and half the depth of the body at the hips, the waist and the chest.
    pub hip_side: f32,
    pub waist_side: f32,
    pub waist_front: f32,
    pub chest_front: f32,
    pub chest_side: f32,
    pub has_tail: bool,
    /// The head from its own bone: half its width at the eyes, its top beside the middle, how far the face and the back of it reach.
    pub head_side: f32,
    pub head_up: f32,
    pub head_front: f32,
    pub head_back: f32,
    /// The eyes above the head's bone; the shoulder joints above and ahead of the upper chest's.
    pub eyes_up: f32,
    /// The tip of the nose, or of the snout, above it.
    pub nose_up: f32,
    pub shoulders_up: f32,
    pub shoulders_ahead: f32,
    /// Half the distance between the feet.
    pub stand_half: f32,
}

impl Body {
    /// The body the animations were composed on. Places given in numbers are its; [`crate::Ctx::fit`] takes them to another.
    pub const REFERENCE: Self = include!("reference.in");
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ArmBones {
    pub shoulder: Option<usize>,
    pub upper: usize,
    pub fore: usize,
    pub hand: usize,
    /// thumb, index, middle, ring, little: up to three joints.
    pub fingers: [Vec<usize>; 5],
}

#[derive(Clone, Debug, Default)]
pub(crate) struct LegBones {
    pub thigh: usize,
    pub shin: usize,
    pub foot: usize,
    pub toes: Option<usize>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Bones {
    pub hips: usize,
    /// The trunk from the hips up, with its part: 0 pelvis, 1 spine, 2 chest, 3 upper chest.
    pub trunk: Vec<(usize, u8)>,
    pub neck: Option<usize>,
    pub head: usize,
    pub eyes: [Option<usize>; 2],
    pub arms: [ArmBones; 2],
    pub legs: [LegBones; 2],
    /// Chains from their base to their tip.
    pub tails: Vec<Vec<usize>>,
    /// Where they begin, and their tips.
    pub ears: [Option<(usize, usize)>; 2],
}

pub(crate) fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The words of a name: `Left_ear.002`, `EarTipL` and `earL` all have the word "ear".
fn words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut last = ' ';
    for c in s.chars() {
        let begins = !last.is_alphabetic() || (c.is_uppercase() && !last.is_uppercase());
        if c.is_alphabetic() {
            if begins {
                out.push(String::new());
            }
            if let Some(w) = out.last_mut() {
                w.extend(c.to_lowercase());
            }
        }
        last = c;
    }
    out
}

fn sided(l: bool, names: &[&str]) -> Vec<String> {
    let (w, c) = if l { ("left", "l") } else { ("right", "r") };
    names.iter().flat_map(|n| [format!("{w}{n}"), format!("{n}{w}"), format!("{n}{c}"), format!("{c}{n}")]).collect()
}

impl Bones {
    pub fn find(c: &Character, s: &Skeleton) -> Result<Self, Missing> {
        use HumanBone as H;
        let names: Vec<String> = s.names.iter().map(|n| norm(n)).collect();
        let named = |c: &[&str]| c.iter().find_map(|c| names.iter().position(|n| n == c));
        let side = |l: bool, c: &[&str]| sided(l, c).iter().find_map(|c| names.iter().position(|n| n == c));
        let hips = c.bone(H::Hips).or_else(|| named(&["hips", "hip", "pelvis"])).ok_or(Missing::Hips)?;
        let head = c.bone(H::Head).or_else(|| named(&["head"])).ok_or(Missing::Head)?;
        // A trunk bone counts only where it is one: between the hips and the head.
        let between = |b: &usize| *b != hips && *b != head && s.under(*b, hips) && s.under(head, *b);
        let mut trunk = vec![(hips, 0u8)];
        for (h, names, k) in [
            (H::Spine, ["spine", "spine1", "abdomen"].as_slice(), 1u8),
            (H::Chest, &["chest", "spine2", "torso"], 2),
            (H::UpperChest, &["upperchest", "chestup", "spine3", "chestupper"], 3),
        ] {
            if let Some(b) = c.bone(h).or_else(|| named(names)).filter(|b| between(b) && trunk.iter().all(|t| t.0 != *b)) {
                trunk.push((b, k));
            }
        }
        let neck = c.bone(H::Neck).or_else(|| named(&["neck", "neck1"])).filter(|b| between(b) && trunk.iter().all(|t| t.0 != *b));

        let mut arms: [ArmBones; 2] = Default::default();
        let mut legs: [LegBones; 2] = Default::default();
        for (k, l) in [true, false].into_iter().enumerate() {
            let pick = |a: H, b: H, n: &[&str]| c.bone(if l { a } else { b }).or_else(|| side(l, n));
            let chain = |v: [usize; 3]| v[0] != v[1] && v[1] != v[2] && s.under(v[1], v[0]) && s.under(v[2], v[1]);
            let upper = pick(H::UpperArmL, H::UpperArmR, &["arm", "upperarm"]).ok_or(Missing::Arms)?;
            let fore = pick(H::LowerArmL, H::LowerArmR, &["elbow", "forearm", "lowerarm"]).ok_or(Missing::Arms)?;
            let hand = pick(H::HandL, H::HandR, &["wrist", "hand"]).ok_or(Missing::Arms)?;
            if !chain([upper, fore, hand]) {
                return Err(Missing::Arms);
            }
            let shoulder = pick(H::ShoulderL, H::ShoulderR, &["shoulder", "clavicle", "collarbone"]).filter(|b| *b != upper && s.under(upper, *b));
            let mut fingers: [Vec<usize>; 5] = Default::default();
            for (f, keys) in [["thumb"].as_slice(), &["index", "point"], &["middle"], &["ring"], &["little", "pinky"]].iter().enumerate() {
                fingers[f] = (0..3u8).filter_map(|j| c.bone(if l { H::FingerL(f as u8, j) } else { H::FingerR(f as u8, j) })).collect();
                if fingers[f].is_empty() {
                    // One line of joints: each under the one before.
                    for i in (hand + 1..s.len()).filter(|&i| s.under(i, hand) && keys.iter().any(|k| names[i].contains(k))) {
                        if fingers[f].len() < 3 && fingers[f].last().is_none_or(|&p| s.under(i, p)) {
                            fingers[f].push(i);
                        }
                    }
                }
            }
            arms[k] = ArmBones { shoulder, upper, fore, hand, fingers };

            let thigh = pick(H::UpperLegL, H::UpperLegR, &["leg", "upperleg", "upleg", "thigh"]).ok_or(Missing::Legs)?;
            let shin = pick(H::LowerLegL, H::LowerLegR, &["knee", "lowerleg", "shin", "calf"]).ok_or(Missing::Legs)?;
            let foot = pick(H::FootL, H::FootR, &["ankle", "foot"]).ok_or(Missing::Legs)?;
            if !chain([thigh, shin, foot]) {
                return Err(Missing::Legs);
            }
            let toes = pick(H::ToesL, H::ToesR, &["toe", "toes", "toebase"]).filter(|b| *b != foot && s.under(*b, foot));
            legs[k] = LegBones { thigh, shin, foot, toes };
        }
        let look = c.eye_look.as_ref();
        let eyes = [
            look.and_then(|e| e.left_eye).or(c.bone(H::EyeL)).or_else(|| side(true, &["eye"])),
            look.and_then(|e| e.right_eye).or(c.bone(H::EyeR)).or_else(|| side(false, &["eye"])),
        ]
        .map(|e| e.filter(|b| *b != head && s.under(*b, head)));
        let mut out = Self { hips, trunk, neck, head, eyes, arms, legs, tails: vec![], ears: [None; 2] };
        out.tails = out.find_tails(c, s);
        out.ears = out.find_ears(c, s);
        Ok(out)
    }

    /// Every bone the humanoid map moves.
    pub fn human(&self) -> impl Iterator<Item = usize> + '_ {
        let arms = self.arms.iter().flat_map(|a| a.shoulder.into_iter().chain([a.upper, a.fore, a.hand]).chain(a.fingers.iter().flatten().copied()));
        let legs = self.legs.iter().flat_map(|l| [l.thigh, l.shin, l.foot].into_iter().chain(l.toes));
        self.trunk.iter().map(|t| t.0).chain(self.neck).chain([self.head]).chain(self.eyes.into_iter().flatten()).chain(arms).chain(legs)
    }

    fn find_tails(&self, c: &Character, s: &Skeleton) -> Vec<Vec<usize>> {
        let mut human = vec![false; s.len()];
        self.human().for_each(|b| human[b] = true);
        // Between a bone and the root the first of the body's own bones is the hips: neither hair nor a trouser's end.
        let at_hips = |i: usize| {
            let mut at = s.parent(i);
            while let Some(p) = at {
                if human[p] {
                    return p == self.hips;
                }
                at = s.parent(p);
            }
            false
        };
        let mut skinned = vec![false; s.len()];
        c.meshes.iter().flat_map(|m| &m.skin_bones).for_each(|b| skinned[*b] = true);
        let is = |i: usize| {
            skinned[i] && !human[i] && words(&s.names[i]).first().is_some_and(|w| w == "tail" || (w.starts_with("tail") && w.len() < 7)) && at_hips(i)
        };
        let mut chains: Vec<Vec<usize>> = vec![];
        for t in (0..s.len()).filter(|&i| is(i)) {
            if let Some(chain) = chains.iter_mut().find(|v| v.last().copied() == s.parent(t)) {
                chain.push(t);
            } else if chains.iter().flatten().all(|&b| !s.under(t, b)) {
                chains.push(vec![t]);
            }
        }
        chains.retain(|v| v.len() > 1);
        if chains.is_empty() {
            // No name says so: a PhysBone in the middle of the hips, longer than a buckle, that leads backward.
            for p in c.phys_bones.iter().filter(|p| p.enabled && !human[p.root] && at_hips(p.root)) {
                let mut chain = vec![p.root];
                while let Some(n) = chain.last().and_then(|&b| s.children(b).find(|c| !p.ignore.contains(c))) {
                    chain.push(n);
                }
                let (a, b) = (s.world_pos(chain[0]), s.world_pos(chain[chain.len() - 1]));
                let tall = s.world_pos(self.hips).y.abs().max(1e-4);
                if chain.len() > 2 && a.x.abs() < 0.06 * tall && b.z < a.z - 0.12 * tall && (b.x - a.x).abs() < 0.25 * tall {
                    chains.push(chain);
                    break;
                }
            }
        }
        chains.truncate(9);
        chains
    }

    fn find_ears(&self, c: &Character, s: &Skeleton) -> [Option<(usize, usize)>; 2] {
        let middle = s.world_pos(self.head).x;
        let mut best: [Option<(bool, f32, (usize, usize))>; 2] = [None; 2];
        for i in (self.head + 1..s.len()).filter(|&i| s.under(i, self.head) && words(&s.names[i]).iter().any(|w| w == "ear" || w == "ears")) {
            // Its own farthest bone, on the side it is on. A PhysBone tells an ear from an earring's holder.
            let tip = (i..s.len()).rfind(|&b| s.under(b, i)).unwrap_or(i);
            let p = s.world_pos(tip);
            let k = usize::from(p.x > middle);
            let moves = c.phys_bones.iter().any(|b| s.under(i, b.root) || s.under(b.root, i));
            let far = p.distance(s.world_pos(self.head));
            if best[k].is_none_or(|(m, d, _)| (moves, far) > (m, d)) {
                best[k] = Some((moves, far, (i, tip)));
            }
        }
        best.map(|b| b.map(|b| b.2))
    }
}

/// Of a sorted list, the value `share` of the way through it.
fn part_of(v: &mut [f32], share: f32) -> Option<f32> {
    v.sort_unstable_by(f32::total_cmp);
    v.get(((v.len().max(1) - 1) as f32 * share) as usize).copied()
}

/// A corner of a mesh as the scene shows it, and which part of the body holds it.
pub(crate) struct Corner {
    pub at: Vec3,
    pub held: u8,
}
pub(crate) const FOOT: u8 = 1;
const HEAD: u8 = 2;
const TRUNK: u8 = 4;
/// Anywhere under the head: hair, ears, hats.
const ON_HEAD: u8 = 8;
const THIGH: u8 = 16;
const SHIN: u8 = 32;
pub(crate) const TOES: u8 = 64;

/// The skeleton with its root at the origin, unturned, its own scale kept; and how high its soles are above that.
pub(crate) fn upright(c: &Character) -> Skeleton {
    let mut s = c.skeleton.clone();
    s.rest_pos[0] = Vec3::ZERO;
    s.rest_rot[0] = Quat::IDENTITY;
    let fix = |v: Vec3| if v.is_finite() && v.min_element().abs() > 1e-6 { v } else { Vec3::ONE };
    s.rest_scale[0] = fix(s.rest_scale[0]);
    s.reset_pose();
    s.update_world();
    s
}

/// The skeleton as the body's surface was bound to it, on its feet: for an avatar saved in its project in a pose nobody stands in (it
/// lies, a leg is up, it is on its head). Its bones are turned back and keep their lengths. None: no mesh says how.
pub(crate) fn as_bound(c: &Character) -> Option<Skeleton> {
    let mut s = upright(c);
    let b = Bones::find(c, &s).ok()?;
    let needs = || b.legs.iter().flat_map(|l| [l.thigh, l.shin, l.foot]).chain([b.hips]);
    let body = c.meshes.iter().filter(|m| needs().all(|n| m.skin_bones.contains(&n))).max_by_key(|m| m.skin_bones.len())?;
    let mut bound: Vec<Option<(Quat, Vec3)>> = vec![None; s.len()];
    for (&i, bind) in body.skin_bones.iter().zip(&body.bind_poses).filter(|(_, m)| m.is_finite() && m.determinant() > 0.0) {
        let (_, turn, at) = bind.inverse().to_scale_rotation_translation();
        bound[i] = Some((turn, at));
    }
    let mid = |of: fn(&LegBones) -> usize| Some((bound[of(&b.legs[0])]?.1 + bound[of(&b.legs[1])]?.1) * 0.5);
    // Its legs say what is up, its hip joints what is right: the mesh's own space can lie any way. (Feet stand a little before or behind
    // the hips, so it is the axis of that space they are nearest to.)
    let legs = (mid(|l| l.thigh)? - mid(|l| l.foot)?).try_normalize()?;
    let up = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| a * legs.dot(a).signum()).into_iter().find(|a| legs.dot(*a) > 0.85).unwrap_or(legs);
    let right = (bound[b.legs[1].thigh]?.1 - bound[b.legs[0].thigh]?.1).reject_from(up).try_normalize()?;
    let upright = Quat::from_mat3(&glam::Mat3::from_cols(right, up, right.cross(up))).inverse();
    for i in b.hips..s.len() {
        if let Some((turn, _)) = bound[i].filter(|_| s.under(i, b.hips)) {
            s.set_world_rot(i, upright * turn);
        }
    }
    let (hips, foot_y) = (s.world_pos(b.hips), b.legs.iter().map(|l| s.world_pos(l.foot).y).fold(f32::INFINITY, f32::min));
    let over = s.parent(b.hips).map_or(Mat4::IDENTITY, |p| s.world[p].inverse());
    s.rest_pos[b.hips] = over.transform_point3(Vec3::new(0.0, hips.y - foot_y, 0.0));
    s.rest_rot = s.local_rot.clone();
    s.reset_pose();
    s.update_world();
    Some(s)
}

pub(crate) fn corners(c: &Character, s: &Skeleton, b: &Bones) -> Vec<Corner> {
    let trunk: Vec<usize> = b.trunk.iter().map(|t| t.0).collect();
    let mut kind = vec![0u8; s.len()];
    for (i, k) in kind.iter_mut().enumerate() {
        if s.under(i, b.legs[0].foot) || s.under(i, b.legs[1].foot) {
            *k |= FOOT;
        }
        if b.legs.iter().filter_map(|l| l.toes).any(|t| s.under(i, t)) {
            *k |= TOES;
        }
        if i == b.head {
            *k |= HEAD;
        }
        if s.under(i, b.head) {
            *k |= ON_HEAD;
        }
        if b.legs.iter().any(|leg| s.under(i, leg.thigh) && !s.under(i, leg.shin)) {
            *k |= THIGH;
        }
        if b.legs.iter().any(|leg| s.under(i, leg.shin) && !s.under(i, leg.foot)) {
            *k |= SHIN;
        }
        if trunk.contains(&i) {
            *k |= TRUNK;
        }
    }
    let mut out = vec![];
    for m in &c.meshes {
        let skin: Vec<Mat4> = m.skin_bones.iter().zip(&m.bind_poses).map(|(&b, bind)| s.world[b] * *bind).collect();
        let mut at = m.positions.clone();
        for shape in m.shapes.iter().filter(|x| x.weight != 0.0) {
            for (v, p, _) in &shape.offsets {
                at[*v as usize] += *p * shape.weight;
            }
        }
        // A hundred thousand corners say no more than ten thousand.
        let step = (at.len() / 20_000).max(1);
        for v in (0..at.len()).step_by(step) {
            let (mut p, mut all, mut by) = (Vec3::ZERO, 0.0, [0.0f32; 7]);
            for (j, w) in m.joints[v].iter().zip(m.weights[v]) {
                if w <= 0.0 {
                    continue;
                }
                p += skin[*j as usize].transform_point3(at[v]) * w;
                all += w;
                for (k, b) in by.iter_mut().enumerate() {
                    if kind[m.skin_bones[*j as usize]] & (1 << k) != 0 {
                        *b += w;
                    }
                }
            }
            if all > 0.0 && p.is_finite() {
                let held = by.iter().enumerate().filter(|(_, w)| **w > 0.5 * all).map(|(k, _)| 1 << k).sum();
                out.push(Corner { at: p / all, held });
            }
        }
    }
    out
}

pub(crate) struct Measured {
    pub arm_clearance: f32,
    /// Metres from the soles to the hips, and where the soles are above the avatar's own origin.
    pub unit: f32,
    pub floor: f32,
    pub body: Body,
    /// Every bone's place at rest, the soles at 0.
    pub at: Vec<Vec3>,
    pub eye_mid: Vec3,
    pub mouth: Vec3,
}

/// Brings the legs of an avatar made with them apart together, as it stands: many are made so, as they are with their arms out, and
/// nobody stands like that. The feet come under the hips, or as far beside them as thick legs and broad feet ask for, never farther
/// than in the mesh; the soles stay flat. All else is measured on it standing.
pub(crate) fn close_legs(c: &Character, s: &mut Skeleton, b: &Bones) {
    let mean = |of: fn(&LegBones) -> usize| {
        let [l, r] = [0, 1].map(|k| s.world_pos(of(&b.legs[k])));
        ((l.x.abs() + r.x.abs()) * 0.5, (l.y + r.y) * 0.5)
    };
    let (hip, knee, ankle) = (mean(|l| l.thigh), mean(|l| l.shin), mean(|l| l.foot));
    let long = hip.1 - ankle.1;
    // (Nor one whose legs are not under it: that is told of when it is measured.)
    if !(long > 1e-4 && knee.1 < hip.1 && knee.1 > ankle.1 && ankle.0 - hip.0 > 0.02 * long) {
        return;
    }
    // How far beside the middle the bones are at a height.
    let beside = |y: f32| {
        let (a, b) = if y > knee.1 { (hip, knee) } else { (knee, ankle) };
        a.0 + (b.0 - a.0) * ((a.1 - y) / (a.1 - b.1)).clamp(0.0, 1.0)
    };
    // How far each part of a leg reaches from its bone toward the other leg. Above these it is where the legs meet.
    const FROM: f32 = 0.35;
    const PARTS: usize = 8;
    let mut inward: [Vec<f32>; PARTS] = Default::default();
    let mut paws = vec![];
    for p in corners(c, s, b) {
        let t = (hip.1 - p.at.y) / long;
        if p.held & FOOT != 0 {
            paws.push((p.at.x.abs() - ankle.0).abs());
        } else if p.held & (THIGH | SHIN) != 0 && (FROM..1.0).contains(&t) {
            inward[((t - FROM) / (1.0 - FROM) * PARTS as f32) as usize].push(beside(p.at.y) - p.at.x.abs());
        }
    }
    let mut feet = hip.0.max(part_of(&mut paws, 0.98).unwrap_or(0.0) * 0.9);
    for (i, part) in inward.iter_mut().enumerate() {
        let t = FROM + (1.0 - FROM) * (i as f32 + 0.5) / PARTS as f32;
        if let Some(thick) = part_of(part, 0.95) {
            feet = feet.max((thick - hip.0 * (1.0 - t)) / t);
        }
    }
    for l in &b.legs {
        let (from, to, sole) = (s.world_pos(l.thigh), s.world_pos(l.foot), s.world_rot[l.foot]);
        let v = to - from;
        let wanted = (feet.min(to.x.abs()).copysign(to.x) - from.x) / v.truncate().length().max(1e-4);
        let turn = wanted.clamp(-1.0, 1.0).asin() - v.x.atan2(-v.y);
        let thigh = Quat::from_rotation_z(turn) * s.world_rot[l.thigh];
        s.set_world_rot(l.thigh, thigh);
        s.set_world_rot(l.foot, sole);
        for i in [l.thigh, l.foot] {
            s.rest_rot[i] = s.local_rot[i];
        }
    }
}

/// How far the surface is from each bone of these tails, most of it, hip heights; and how much of a tail's length has any on it.
pub(crate) fn thick(c: &Character, s: &Skeleton, tails: &[Vec<usize>], unit: f32) -> Vec<(Vec<f32>, f32)> {
    let mut of: Vec<Option<(usize, usize)>> = vec![None; s.len()];
    for (t, tail) in tails.iter().enumerate() {
        for (k, &b) in tail.iter().enumerate() {
            of[b] = Some((t, k));
        }
    }
    // Where each bone is along its tail, metres.
    let had: Vec<Vec<f32>> = tails.iter().map(|t| t.iter().scan((0.0, None), |(sum, last), &b| {
        let p = s.world_pos(b);
        *sum += last.replace(p).map_or(0.0, |l: Vec3| l.distance(p));
        Some(*sum)
    }).collect()).collect();
    let mut ends: Vec<Vec<f32>> = vec![vec![]; tails.len()];
    let mut far: Vec<Vec<Vec<f32>>> = tails.iter().map(|t| vec![vec![]; t.len()]).collect();
    for m in &c.meshes {
        let mine: Vec<_> = m.skin_bones.iter().zip(&m.bind_poses).map(|(&b, bind)| of[b].map(|at| (at, s.world[b] * *bind))).collect();
        if mine.iter().all(Option::is_none) {
            continue;
        }
        for v in (0..m.positions.len()).step_by((m.positions.len() / 20_000).max(1)) {
            let most = (0..4).max_by(|a, b| m.weights[v][*a].total_cmp(&m.weights[v][*b])).unwrap_or(0);
            let Some(((t, k), skin)) = mine.get(usize::from(m.joints[v][most])).copied().flatten() else { continue };
            let p = skin.transform_point3(m.positions[v]);
            let from = s.world_pos(tails[t][k]);
            let way = tails[t].get(k + 1).map_or(Vec3::ZERO, |&n| s.world_pos(n) - from);
            let along = ((p - from).dot(way) / way.length_squared().max(1e-9)).clamp(0.0, 1.0);
            far[t][k].push(p.distance(from + way * along) / unit);
            ends[t].push(had[t][k] + way.length() * along);
        }
    }
    let thick = far.into_iter().map(|t| t.into_iter().map(|mut v| part_of(&mut v, 0.7).filter(|r| r.is_finite()).unwrap_or(0.02).clamp(0.01, 0.2)).collect());
    let seen = ends.iter_mut().zip(&had).map(|(v, had)| match (part_of(v, 0.98), had.last()) {
        (Some(end), Some(all)) if *all > 1e-5 && end.is_finite() => (end / all).clamp(0.25, 1.0),
        _ => 1.0,
    });
    thick.zip(seen).collect()
}

/// `palm` is how far the middle of the palm is from the wrist, metres.
pub(crate) fn measure(c: &Character, s: &Skeleton, b: &Bones, palm: f32) -> Result<Measured, Missing> {
    let mut v = corners(c, s, b);
    if v.is_empty() {
        return Err(Missing::Mesh);
    }
    let mut at: Vec<Vec3> = (0..s.len()).map(|i| s.world_pos(i)).collect();
    let lies = |why: &'static str, floor: f32| {
        let cm = |y: f32| (y * 100.0).round() as i32;
        let legs = |of: fn(&LegBones) -> usize| [0, 1].map(|k| cm(at[of(&b.legs[k])].y));
        Missing::NotStanding(Lies { why, head: cm(at[b.head].y), hips: cm(at[b.hips].y), thighs: legs(|l| l.thigh), feet: legs(|l| l.foot), floor: cm(floor) })
    };
    if at.iter().any(|p| !p.is_finite()) {
        return Err(lies("a bone is nowhere", 0.0)); // i18n: not shown (the log)
    }
    let foot_y = at[b.legs[0].foot].y.min(at[b.legs[1].foot].y);
    let tall = at[b.hips].y - foot_y;
    let mut floor = v.iter().filter(|p| p.held & FOOT != 0).map(|p| p.at.y).fold(f32::INFINITY, f32::min);
    if !floor.is_finite() || floor > foot_y || foot_y - floor > tall {
        floor = 0.0f32.min(foot_y);
        // Nothing of its feet is drawn, and it stands far above its own origin: the ground is no lower than all there is of it.
        let lowest = v.iter().map(|p| p.at.y).fold(f32::INFINITY, f32::min);
        if tall < 0.3 * (at[b.hips].y - floor) && lowest > floor {
            floor = lowest.min(foot_y);
        }
    }
    if floor.abs() < 0.01 * tall {
        floor = 0.0;
    }
    let unit = at[b.hips].y - floor;
    let wrong = [
        (!unit.is_finite() || unit < 1e-4, "it has no height"), // i18n: not shown (the log)
        (b.legs.iter().any(|l| at[l.thigh].y <= at[l.foot].y), "a foot is not under its hip"), // i18n: not shown (the log)
        (at[b.head].y <= at[b.hips].y, "its head is not above its hips"), // i18n: not shown (the log)
        (tall < 0.3 * unit, "its feet are far above the ground"), // i18n: not shown (the log)
    ];
    if let Some((_, why)) = wrong.into_iter().find(|w| w.0) {
        return Err(lies(why, floor));
    }
    at.iter_mut().for_each(|p| p.y -= floor);
    v.iter_mut().for_each(|p| p.at.y -= floor);

    let held = |k: u8| v.iter().filter(move |p| p.held & k != 0).map(|p| p.at);
    let (mut toe, mut heel, mut foot_half) = (0.0f32, 0.0f32, 0.0f32);
    for p in held(FOOT).filter(|p| p.y < 0.03 * unit) {
        let ankle = b.legs.iter().map(|l| at[l.foot]).min_by(|a, b| (a.x - p.x).abs().total_cmp(&(b.x - p.x).abs())).unwrap_or(p);
        toe = toe.max((p.z - ankle.z) / unit);
        heel = heel.max((ankle.z - p.z) / unit);
        foot_half = foot_half.max((p.x - ankle.x).abs() / unit);
    }
    if toe < 0.02 {
        (toe, heel, foot_half) = (0.16, 0.05, 0.05);
    }
    let (toe, heel, foot_half) = (toe.min(0.5), heel.min(0.4), foot_half.min(0.3));
    let bend = toes_bend(&at, b, 0, toe, unit);

    let head = at[b.head];
    let mut on_head: Vec<Vec3> = held(HEAD).collect();
    if on_head.len() < 24 {
        on_head = held(ON_HEAD).collect();
    }
    let height = on_head.iter().map(|p| p.y).fold(head.y, f32::max) / unit;
    let height = if height * unit - head.y < 0.02 * unit { head.y / unit + 0.2 } else { height };
    let top = held(ON_HEAD).map(|p| p.y).fold(0.0, f32::max) / unit;
    let view = c.view_position - Vec3::Y * floor;
    let eye_mid = match b.eyes {
        [Some(l), Some(r)] => (at[l] + at[r]) * 0.5,
        _ if (head.y..height * unit).contains(&view.y) => view,
        _ => Vec3::new(head.x, head.y + (height * unit - head.y) * 0.45, on_head.iter().map(|p| p.z).fold(head.z, f32::max) - 0.03 * unit),
    };
    // The nose is what is farthest ahead below the eyes: a snout's end too.
    let ahead = on_head.iter().filter(|p| p.x.abs() < 0.02 * unit && p.y < eye_mid.y).fold(eye_mid, |a, p| if p.z > a.z { *p } else { a });
    let muzzle = ahead.z;
    let size = (height * unit - head.y).max(0.02 * unit);
    let near_eyes = || on_head.iter().filter(|p| (p.y - eye_mid.y).abs() < 0.3 * size && p.z < eye_mid.z);
    let side = part_of(&mut near_eyes().map(|p| (p.x - head.x).abs()).collect::<Vec<_>>(), 0.95).unwrap_or(0.4 * size);
    let back = part_of(&mut near_eyes().map(|p| head.z - p.z).collect::<Vec<_>>(), 0.98).unwrap_or(0.4 * size);

    // The top of it beside the middle, where a tuft or a hat's point does not count.
    let beside = on_head.iter().filter(|p| (0.35 * side..0.65 * side).contains(&(p.x - head.x).abs()) && p.z < head.z + 0.3 * side);
    let skull = part_of(&mut beside.map(|p| p.y - head.y).collect::<Vec<_>>(), 0.95).unwrap_or(size).max(0.3 * size);

    let trunk: Vec<Vec3> = held(TRUNK).collect();
    let slab = |y: f32| {
        let (mut x, mut z) = (0.0f32, 0.0f32);
        for p in trunk.iter().filter(|p| (p.y - y).abs() < 0.035 * unit) {
            (x, z) = (x.max(p.x.abs()), z.max(p.z));
        }
        (x / unit, z / unit)
    };
    let chest = at[b.trunk[b.trunk.len() - 1].0];
    let arm = &b.arms[0];
    let shoulder = at[arm.upper];
    let or = |v: f32, r: f32| if v > 0.02 { v } else { r };
    let half = shoulder.x.abs() / unit;
    let hip_half = at[b.legs[0].thigh].x.abs() / unit;
    let (waist, breast) = (slab(at[b.trunk.get(1).unwrap_or(&b.trunk[0]).0].y), slab((shoulder.y + chest.y) * 0.5));
    let long = |a: usize, b: usize| (at[b] - at[a]).length() / unit;
    let tail = b.tails.first().map_or(0.0, |t| t.windows(2).map(|p| long(p[0], p[1])).sum());
    // What is as large as on the body the animations were composed on.
    let face = unit * (skull / unit / Body::REFERENCE.head_up).clamp(0.5, 1.6);
    let body = Body {
        height,
        top: top.clamp(height, height * 1.6),
        eyes: eye_mid.y / unit,
        shoulders: shoulder.y / unit,
        shoulder_half: half,
        hip_half,
        arm: long(arm.upper, arm.fore) + long(arm.fore, arm.hand) + palm / unit,
        upper_arm: long(arm.upper, arm.fore),
        forearm: long(arm.fore, arm.hand),
        thigh: long(b.legs[0].thigh, b.legs[0].shin),
        shin: long(b.legs[0].shin, b.legs[0].foot),
        ankle: at[b.legs[0].foot].y / unit,
        toe,
        heel,
        ball: toe * (0.82 - 0.27 * bend),
        foot_half,
        tail,
        hip_side: or(slab(at[b.legs[0].thigh].y).0, hip_half * 1.8),
        waist_side: or(waist.0, hip_half * 1.5),
        waist_front: or(waist.1, half * 0.7),
        chest_front: or(breast.1, half * 0.8),
        chest_side: or(breast.0, half),
        has_tail: !b.tails.is_empty(),
        head_side: side / unit,
        head_up: skull / unit,
        head_front: ((muzzle - head.z) / unit).max(0.02),
        head_back: (back / unit).max(0.02),
        eyes_up: (eye_mid.y - head.y) / unit,
        nose_up: (ahead.y.clamp(eye_mid.y - 0.12 * face, eye_mid.y - 0.02 * face) - head.y) / unit,
        shoulders_up: (shoulder.y - chest.y) / unit,
        shoulders_ahead: (shoulder.z - chest.z) / unit,
        stand_half: at[b.legs[0].foot].x.abs() / unit,
    };
    // Include the thighs: a trunk-only section misses the widest part
    // of a muscular body. Ignore stray vertices and distant attachments.
    let mut sides: Vec<_> = held(THIGH | TRUNK).filter(|p| (p.y - unit).abs() < 0.20 * unit && p.z.abs() < 0.35 * unit).map(|p| p.x.abs() / unit).collect();
    let side = part_of(&mut sides, 0.98).unwrap_or(body.hip_side);
    let arm_clearance = ((side + 0.07 - half) / (body.upper_arm + body.forearm).max(0.1)).clamp(0., 0.38).asin().to_degrees();
    Ok(Measured {
        arm_clearance,
        unit,
        floor,
        body,
        at,
        eye_mid,
        mouth: Vec3::new(0.0, eye_mid.y - 0.06 * face, muzzle),
    })
}

/// 1 a toe joint at the ball of the foot, which stays flat while the heel rises; 0 a paw that tips as a whole.
pub(crate) fn toes_bend(at: &[Vec3], b: &Bones, k: usize, toe: f32, unit: f32) -> f32 {
    let l = &b.legs[k];
    l.toes.map_or(0.0, |t| crate::anim::remap((at[t].z - at[l.foot].z) / unit, toe * 0.2, toe * 0.45, 0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ear_is_told_from_words_that_only_contain_it() {
        let has = |n: &str| words(n).iter().any(|w| w == "ear");
        assert!(["Ear1_L", "Left_ear.002", "EarTipL", "FoxEar", "ear"].into_iter().all(has));
        assert!(!["Beard", "earring_L", "Heart", "Gear", "BearHat"].into_iter().any(has));
    }
}
