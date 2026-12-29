//! What of the body is under the mouse.
use crate::physbone::PhysBoneChain;
use crate::rig::{Part, Rig};
use crate::skeleton::Skeleton;
use glam::Vec3;

/// Where it is touched. What lies elsewhere counts as the nearest of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Spot {
    Head,
    Nose,
    EarL,
    EarR,
    ShoulderL,
    ShoulderR,
    ArmL,
    ArmR,
    HandL,
    HandR,
    Chest,
    Back,
    Tail,
}
pub const SPOTS: [Spot; 13] = {
    use Spot::*;
    [Head, Nose, EarL, EarR, ShoulderL, ShoulderR, ArmL, ArmR, HandL, HandR, Chest, Back, Tail]
};

impl Spot {
    /// 0 left, 1 right, for what there are two of.
    pub fn side(self) -> Option<usize> {
        use Spot::*;
        match self {
            EarL | ShoulderL | ArmL | HandL => Some(0),
            EarR | ShoulderR | ArmR | HandR => Some(1),
            _ => None,
        }
    }
    /// The part that moves with it.
    pub fn part(self) -> Part {
        use Spot::*;
        match self {
            Head | Nose | EarL | EarR => Part::Head,
            ShoulderL | ShoulderR | Chest | Back => Part::UpperChest,
            ArmL => Part::ForearmL,
            ArmR => Part::ForearmR,
            HandL => Part::HandL,
            HandR => Part::HandR,
            Tail => Part::TailBase,
        }
    }
    pub fn name(self) -> &'static str {
        use Spot::*;
        match self {
            Head => "head",
            Nose => "nose",
            EarL => "ear-l",
            EarR => "ear-r",
            ShoulderL => "shoulder-l",
            ShoulderR => "shoulder-r",
            ArmL => "arm-l",
            ArmR => "arm-r",
            HandL => "hand-l",
            HandR => "hand-r",
            Chest => "chest",
            Back => "back",
            Tail => "tail",
        }
    }
    pub fn named(name: &str) -> Option<Self> {
        SPOTS.into_iter().find(|s| s.name() == name)
    }
}

/// A place on it, metres.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub spot: Spot,
    pub at: Vec3,
    /// Into the body, one long.
    pub way: Vec3,
    /// Along the ray.
    pub depth: f32,
    /// A leg: it is pushed there, but not held.
    pub low: bool,
    /// The end of a PhysBone that is there: (chain, bone).
    pub link: Option<(usize, usize)>,
}

/// The nearest of the body under this ray.
pub fn hit(rig: &Rig, s: &Skeleton, chains: &[PhysBoneChain], eye: Vec3, dir: Vec3) -> Option<Hit> {
    use Part::*;
    let (u, b) = (rig.unit, &rig.body);
    let part = |p| rig.part(s, p);
    let at = |p| part(p).0;
    let mut best: Option<Hit> = None;
    // A bone with flesh round it: nearer than what was found before.
    let mut bone = |from: Vec3, to: Vec3, thick: f32, low: bool, of: &dyn Fn(Vec3) -> Spot| {
        const N: usize = 10;
        let r = thick * u;
        for i in 0..=N {
            let mid = from.lerp(to, i as f32 / N as f32);
            let along = (mid - eye).dot(dir);
            let off = (eye + dir * along).distance(mid);
            if along <= 0.0 || off > r {
                continue;
            }
            let depth = along - (r * r - off * off).sqrt();
            if best.is_none_or(|b| depth < b.depth) {
                let at = eye + dir * depth;
                let inward = (mid - at).normalize_or(dir);
                best = Some(Hit { spot: of(at), at, way: (inward * 0.75 + dir * 0.5).normalize(), depth, low, link: None });
            }
        }
    };
    let (head, turn) = part(Head);
    let of_head = |v: Vec3| head + turn * v * u;
    let nose = Vec3::new(0.0, b.nose_up, b.head_front);
    let in_head = |p: Vec3| {
        let v = turn.inverse() * (p - head) / u;
        if v.distance(nose) < (0.42 * b.head_side).max(0.045) { Spot::Nose } else { Spot::Head }
    };
    let ball = (b.head_side * 0.95).max(0.05);
    bone(of_head(Vec3::Y * ball * 0.5), of_head(Vec3::Y * (b.head_up - ball).max(ball * 0.6)), ball, false, &in_head);
    bone(of_head(Vec3::new(0.0, b.nose_up * 0.7, 0.0)), of_head(Vec3::new(0.0, b.nose_up, (b.head_front - 0.045).max(0.0))), 0.055, false, &in_head);
    let trunk = part(UpperChest);
    let in_trunk = |p: Vec3| {
        let v = trunk.1.inverse() * (p - trunk.0) / u;
        if v.x.abs() > b.shoulder_half * 0.72 && v.y > b.shoulders_up - 0.07 {
            if v.x < 0.0 { Spot::ShoulderL } else { Spot::ShoulderR }
        } else if v.z < 0.0 {
            Spot::Back
        } else {
            Spot::Chest
        }
    };
    let top = trunk.0 + trunk.1 * Vec3::Y * b.shoulders_up * 0.6 * u;
    bone(at(Hips), at(Chest), b.waist_side * 0.95, false, &in_trunk);
    bone(at(Chest), top, b.chest_side * 0.8, false, &in_trunk);
    bone(top, head, 0.06, false, &in_trunk);
    let thick = 0.05 * (b.shoulder_half / crate::measure::Body::REFERENCE.shoulder_half).clamp(0.7, 1.5);
    for (upper, fore, hand, sides) in [(UpperArmL, ForearmL, HandL, [Spot::ShoulderL, Spot::ArmL, Spot::HandL]), (UpperArmR, ForearmR, HandR, [Spot::ShoulderR, Spot::ArmR, Spot::HandR])]
    {
        let (a, e, h) = (at(upper), at(fore), at(hand));
        let near = b.upper_arm * 0.35 * u;
        bone(a, e, thick * 1.15, false, &|p| if p.distance(a) < near + thick * u { sides[0] } else { sides[1] });
        bone(e, h, thick, false, &|p| if p.distance(h) < b.forearm * 0.45 * u { sides[2] } else { sides[1] });
        bone(h, h, thick * 1.35, false, &|_| sides[2]);
    }
    for (thigh, shin, foot, ball, spot) in [(ThighL, ShinL, FootL, BallL, Spot::HandL), (ThighR, ShinR, FootR, BallR, Spot::HandR)] {
        bone(at(thigh), at(shin), 0.085 * rig.wide(), true, &|_| spot);
        bone(at(shin), at(foot), 0.055 * rig.wide(), true, &|_| spot);
        bone(at(foot), at(ball), 0.05, true, &|_| spot);
    }
    // Ears and tail are thin: what is about under the mouse counts, unless the body is before it.
    let before = best.map_or(f32::MAX, |b| b.depth);
    let mut near = 1.0;
    for (i, c) in chains.iter().enumerate().filter(|(_, c)| c.grabbable()) {
        for (b, _, from, to) in c.bones(s) {
            let depth = (to - eye).dot(dir);
            let on = eye + dir * depth;
            let off = on.distance(to) / (0.05 * u + from.distance(to) * 0.6);
            let mine = rig.tails.iter().any(|t| s.under(b, t[0]));
            // (An ear's root is in the head.)
            let slack = if mine { 0.03 } else { b_ear(rig, b, s) * 0.14 };
            if depth > 0.0 && off < near && depth < before + slack * u {
                near = off;
                let spot = if mine {
                    Spot::Tail
                } else if s.under(b, rig.head_bone()) {
                    let v = turn.inverse() * (to - head) / u;
                    match (b_ear(rig, b, s) > 0.0, v.x < 0.0) {
                        (true, true) => Spot::EarL,
                        (true, false) => Spot::EarR,
                        _ => Spot::Head,
                    }
                } else {
                    in_trunk(to)
                };
                best = Some(Hit { spot, at: on, way: dir, depth, low: false, link: Some((i, b)) });
            }
        }
    }
    best
}

/// 1 for a bone of an ear.
fn b_ear(rig: &Rig, bone: usize, s: &Skeleton) -> f32 {
    let of = |ear: Option<usize>| {
        // What is remembered of an ear is its tip: up from there to the head.
        let mut at = ear?;
        if s.under(bone, at) {
            return Some(1.0);
        }
        loop {
            if at == bone {
                return Some(1.0);
            }
            match s.parent(at) {
                Some(p) if p != rig.head_bone() => at = p,
                _ => return None,
            }
        }
    };
    rig.ear_tips().into_iter().find_map(of).unwrap_or(0.0)
}
