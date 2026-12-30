//! From where head, hands, hips and feet are to the turn of every joint between them. No memory but what keeps an elbow on the side
//! it was on.
use super::Pose;
use super::body::{Body, HEAD, HIPS, Joints, NECK, arm, leg, side};
use crate::anim::{curve, smooth};
use crate::rig::{RISES, Rig, onto};
use glam::{Quat, Vec3};

/// Where the trunk ends below: known, or whatever the spine leads to from the head.
#[derive(Clone, Copy, Debug)]
pub struct Trunk {
    /// The turn of the hips.
    pub hips: Quat,
    /// The turn of the chest; with `hips_at` only a wish, unless `chest_held`.
    pub chest: Quat,
    pub chest_held: f32,
    /// Where the hips' joint is, and how much that counts: 0 they hang from the head by a natural spine.
    pub hips_at: Vec3,
    pub hips_held: f32,
    /// The spine stretches rather than the hips give way.
    pub stretch: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Limb {
    /// Wrist or ankle.
    pub end: Pose,
    /// Where elbow or knee is seen to be, and how much that counts.
    pub middle: Vec3,
    pub middle_held: f32,
    /// How far the toes stay behind as the heel rises, 0 to 1.
    pub toes: f32,
}

/// What is kept of an arm from one moment to the next.
#[derive(Clone, Copy, Debug, Default)]
pub struct ArmMemory {
    /// The hand's turn against the forearm about its length, radians, not wrapped.
    twist: Option<f32>,
}

/// The turn of `q` about `axis`, radians, -PI to PI.
pub fn about(q: Quat, axis: Vec3) -> f32 {
    let a = 2.0 * axis.dot(Vec3::new(q.x, q.y, q.z)).atan2(q.w);
    wrap(a)
}
pub fn wrap(a: f32) -> f32 {
    a - std::f32::consts::TAU * (a / std::f32::consts::TAU).round()
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}
/// Which way a turn faces, over the ground, whether it nods or lies: radians, + to the right.
pub fn facing(q: Quat) -> f32 {
    let (f, u) = (q * Vec3::Z, q * Vec3::Y);
    let v = flat(f) - flat(u) * f.y;
    v.x.atan2(v.z)
}

/// How far behind the hips a head goes, radians, seen from those: a back hardly bends backward. A tracker on the waist that is taken for some
/// centimetres off where it is says it does all the same, and the body stands there with its belly ahead, its shoulders behind it and its neck ahead
/// again (2026-12-30). Up to half of it as it is, then ever less: the hips are not quite where they are said to be.
const BACK: f32 = 0.10;

/// The way from the hips, turned so, to the head, as a back allows it.
fn upheld(b: &Body, hips: Quat, way: Vec3) -> Vec3 {
    let own = hips.inverse() * way;
    let ahead = |v: Vec3| v.z.atan2(v.y);
    let behind = ahead(b.stood(HEAD) - b.stood(HIPS)) - ahead(own);
    let free = BACK * 0.5;
    if own.y <= 0.0 || behind <= free {
        return way;
    }
    let most = free + (BACK - free) * ((behind - free) / (BACK - free)).tanh();
    // (Who lies across their hips is no such thing.)
    let much = smooth(own.normalize_or(Vec3::Y).y / 0.5);
    hips * (Quat::from_rotation_x((behind - most) * much) * own)
}

/// The trunk and the head. The head's joint is exactly where it is asked for.
pub fn trunk(b: &Body, j: &mut Joints, head: Pose, t: &Trunk) {
    let mids: [usize; 3] = [1, 2, 3];
    let n = mids.iter().filter(|&&i| b.has(i)).count().max(1) as f32;
    let has_neck = b.has(NECK);
    // Turns from the hips to the chest, shared by the joints there are; the neck takes less than half of what is left.
    let set = |j: &mut Joints, chest: Quat, bow: f32, stretch: Vec3| {
        (j.at[HIPS], j.turn[HIPS]) = (Vec3::ZERO, t.hips);
        let mut k = 0.0;
        for i in mids.into_iter().filter(|&i| b.has(i)) {
            k += 1.0;
            let share = k / n;
            // A back that rounds: its lower part leans back, its upper part ahead.
            let bent = if n > 1.0 { bow * (2.0 * (k - 1.0) / (n - 1.0) - 1.0) } else { 0.0 };
            let q = t.hips.slerp(chest, share) * Quat::from_rotation_x(bent);
            j.hang(b, i, q);
            j.at[i] += stretch / (n + 1.0);
        }
        let top = j.turn[b.chest];
        if has_neck {
            j.hang(b, NECK, top.slerp(head.turn, 0.42));
            j.at[NECK] += stretch * 0.5 / (n + 1.0);
        }
        j.hang(b, HEAD, head.turn);
        j.at[HEAD] += stretch * if has_neck { 0.5 } else { 1.0 } / (n + 1.0);
        j.at[HEAD]
    };
    let mut chest = t.chest;
    let mut top = set(j, chest, 0.0, Vec3::ZERO);
    if t.hips_held > 0.0 {
        // The hips are where they are, as far as the spine lets them.
        let free = head.at - top;
        let want = head.at - free.lerp(t.hips_at, t.hips_held);
        let want = want.lerp(upheld(b, t.hips, want), 1.0 - t.chest_held);
        for _ in 0..4 {
            let d = Quat::from_rotation_arc(top.normalize_or(Vec3::Y), want.normalize_or(Vec3::Y));
            let q = Quat::IDENTITY.slerp(d, 1.25 * (1.0 - t.chest_held));
            chest = (q * chest).normalize();
            top = set(j, chest, 0.0, Vec3::ZERO);
        }
        let (have, need) = (top.length(), want.length());
        let over = have - need;
        if over > 0.0 {
            // Longer than the way there: the hips give a little, then the back rounds, then the hips give the rest.
            let gives = over.min(0.03 * have);
            let (mut low, mut high) = (0.0f32, 0.65f32);
            if over > gives {
                for _ in 0..7 {
                    let mid = (low + high) * 0.5;
                    if set(j, chest, mid, Vec3::ZERO).length() > need + gives { low = mid } else { high = mid }
                }
                top = set(j, chest, high, Vec3::ZERO);
                // Rounding tips the line from hips to head: back onto it.
                let d = Quat::from_rotation_arc(top.normalize_or(Vec3::Y), want.normalize_or(Vec3::Y));
                chest = (Quat::IDENTITY.slerp(d, 1.0 - t.chest_held) * chest).normalize();
                top = set(j, chest, high, Vec3::ZERO);
            }
        } else if t.stretch {
            top = set(j, chest, 0.0, want - top);
        }
    }
    let shift = head.at - top;
    for i in 0..=HEAD {
        j.at[i] += shift;
    }
}

/// Which way an elbow falls for a wrist in this direction from the shoulder, in the chest's axes with out to the side +X. Six
/// directions, each as people hold their arms, and what is between them between them: it changes nowhere at once.
fn falls(d: Vec3) -> Vec3 {
    let part = |x: f32| x.max(0.0).powi(2);
    // Out and across, up and down, ahead and behind.
    Vec3::new(0.0, -0.9, -0.5) * part(d.x)
        + Vec3::new(0.0, -1.0, 0.25) * part(-d.x)
        + Vec3::new(1.0, 0.0, 0.35) * part(d.y)
        + Vec3::new(0.42, 0.0, -1.0) * part(-d.y)
        + Vec3::new(0.40, -1.0, 0.0) * part(d.z)
        + Vec3::new(1.0, -0.15, 0.0) * part(-d.z)
}

/// How far a shoulder comes up and ahead for an arm in this direction (the chest's axes, out +X): degrees.
fn raised(d: Vec3) -> (f32, f32) {
    let up = d.dot(-Vec3::Y).clamp(-1.0, 1.0).acos().to_degrees();
    // Across the chest it comes along, and behind the back it goes back.
    (curve(up, &RISES), 10.0 * d.z.clamp(-0.6, 1.0) + 14.0 * smooth(-d.x) * d.z.max(0.0))
}

fn mirrored(v: Vec3, sg: f32) -> Vec3 {
    Vec3::new(v.x * sg, v.y, v.z)
}

/// The middle of two bones that reach from `from` to `to`, and where they then end.
fn bent(from: Vec3, to: Vec3, l1: f32, l2: f32, least: f32, pole: Vec3) -> (Vec3, Vec3) {
    let v = to - from;
    // The last of the way is taken slowly: a limb that straightens at once snaps.
    let long = l1 + l2;
    let soft = 0.985 * long;
    let d = v.length();
    let d = if d > soft { soft + (0.9995 * long - soft) * (1.0 - (-(d - soft) / (0.9995 * long - soft)).exp()) } else { d };
    let d = d.max(least);
    let dir = v.normalize_or(-Vec3::Y);
    let side = (pole - dir * dir.dot(pole)).normalize_or(dir.any_orthonormal_vector());
    let along = (l1 * l1 - l2 * l2 + d * d) / (2.0 * d);
    let off = (l1 * l1 - along * along).max(0.0).sqrt();
    (from + dir * along + side * off, from + dir * d)
}

/// Shoulder, elbow and hand. The hand is turned exactly as asked, and is there where the arm reaches.
pub fn arm_to(rig: &Rig, b: &Body, j: &mut Joints, k: usize, g: &Limb, m: &mut ArmMemory) {
    let (sg, a) = (side(k), arm(k));
    let (up, fore, hand) = (a + 1, a + 2, a + 3);
    let chest = j.turn[b.chest];
    let (l1, l2) = (b.long(fore), b.long(hand));
    let long = l1 + l2;
    let own = |v: Vec3| mirrored(chest.inverse() * v, sg);
    let set_shoulder = |j: &mut Joints, dir: Vec3, short: f32| {
        if b.has(a) {
            let (lift, reach) = raised(dir);
            // An arm that does not get there is helped by the shoulder.
            let lift = lift + 14.0 * short * dir.y.max(-0.2);
            let reach = reach + 22.0 * short * dir.z.max(0.0);
            j.hang(b, a, chest * Quat::from_rotation_z(sg * lift.to_radians()) * Quat::from_rotation_y(-sg * reach.to_radians()));
        }
        j.at[up] = j.at[b.parent[up]] + j.turn[b.parent[up]] * b.off[up];
    };
    set_shoulder(j, own((g.end.at - (j.at[b.chest] + chest * (b.off[a] + b.off[up]))).normalize_or(-Vec3::Y)), 0.0);
    let mut elbow = Vec3::ZERO;
    let mut end = Vec3::ZERO;
    let mut pole = Vec3::ZERO;
    for round in 0..2 {
        let v = g.end.at - j.at[up];
        let dir = v.normalize_or(-Vec3::Y);
        let d = own(dir);
        let short = smooth((v.length() / long - 0.93) / 0.2);
        set_shoulder(j, d, short);
        let from = j.at[up];
        let dir = (g.end.at - from).normalize_or(-Vec3::Y);
        let natural = chest * mirrored(falls(own(dir)), sg);
        pole = (natural - dir * dir.dot(natural)).normalize_or(chest * -Vec3::Z);
        // No elbow folds further than about 150 degrees.
        let least = (l1 * l1 + l2 * l2 - 2.0 * l1 * l2 * 0.866).max(0.0).sqrt();
        (elbow, end) = bent(from, g.end.at, l1, l2, least, pole);
        // A hand turned further than a forearm turns takes the elbow along.
        let lies = onto(-Vec3::Y, -Vec3::Z, end - elbow, pole);
        let axis = lies * -Vec3::Y;
        let raw = about(g.end.turn * lies.inverse(), axis);
        let twist = match m.twist {
            Some(t) if round == 0 => {
                let near = raw + std::f32::consts::TAU * ((t - raw) / std::f32::consts::TAU).round();
                // It is on this side until it is clearly on the other.
                if near.abs() > 3.9 { raw } else { near }
            }
            Some(t) => raw + std::f32::consts::TAU * ((t - raw) / std::f32::consts::TAU).round(),
            None => raw,
        };
        m.twist = Some(twist);
        let easy = 0.85;
        let over = twist.signum() * (twist.abs() - easy).max(0.0);
        // Straight on, the elbow's circle and the forearm's turn are one; folded, they are not.
        let same = dir.dot(axis).max(0.0) * smooth(own(dir).z + own(dir).y + 1.1);
        let swing = (over * 0.62 * same).clamp(-1.05, 1.05);
        let mut p = Quat::from_axis_angle(dir, swing) * pole;
        if g.middle_held > 0.0 {
            let seen = g.middle - from;
            let seen = seen - dir * dir.dot(seen);
            // Near the line from shoulder to hand it says nothing of the side.
            let k = g.middle_held * smooth(seen.length() / (0.08 * long));
            let turn = about(Quat::from_rotation_arc(p, seen.normalize_or(p)), dir);
            p = Quat::from_axis_angle(dir, turn * k) * p;
        }
        pole = p;
        (elbow, end) = bent(from, g.end.at, l1, l2, least, pole);
    }
    let from = j.at[up];
    let full = onto(-Vec3::Y, -Vec3::Z, elbow - from, pole);
    j.turn[up] = rig.upper_arm_turn(k, chest, full);
    j.at[fore] = elbow;
    // The forearm's bone has half of the hand's turn: the skin between is wrung over its whole length.
    let lies = onto(-Vec3::Y, -Vec3::Z, end - elbow, pole);
    let axis = lies * -Vec3::Y;
    let raw = about(g.end.turn * lies.inverse(), axis);
    let twist = m.twist.map_or(raw, |t| raw + std::f32::consts::TAU * ((t - raw) / std::f32::consts::TAU).round());
    j.turn[fore] = Quat::from_axis_angle(axis, twist.clamp(-3.6, 3.6) * 0.5) * lies;
    j.at[hand] = end;
    j.turn[hand] = g.end.turn;
}

/// Thigh, shin, foot and toes. The foot is turned as asked, and is there where the leg reaches.
pub fn leg_to(rig: &Rig, b: &Body, j: &mut Joints, k: usize, g: &Limb) {
    let l = leg(k);
    let (thigh, shin, foot, toes) = (l, l + 1, l + 2, l + 3);
    let hips = j.turn[HIPS];
    j.at[thigh] = j.at[HIPS] + hips * b.off[thigh];
    let from = j.at[thigh];
    let (l1, l2) = (b.long(shin), b.long(foot));
    let dir = (g.end.at - from).normalize_or(-Vec3::Y);
    // Where a knee looks: as the hips do and as the foot does, each carried along the shortest way to where the leg leads.
    let of_hips = Quat::from_rotation_arc(hips * -Vec3::Y, dir) * hips * Vec3::Z;
    let of_foot = Quat::from_rotation_arc(g.end.turn * -Vec3::Y, dir) * g.end.turn * Vec3::Z;
    let mut pole = of_hips * 0.5 + of_foot * 0.5;
    if pole.length_squared() < 0.02 {
        pole = of_hips;
    }
    pole = (pole - dir * dir.dot(pole)).normalize_or(of_hips);
    if g.middle_held > 0.0 {
        let seen = g.middle - from;
        let seen = seen - dir * dir.dot(seen);
        let k = g.middle_held * smooth(seen.length() / (0.10 * (l1 + l2)));
        let turn = about(Quat::from_rotation_arc(pole, seen.normalize_or(pole)), dir);
        pole = Quat::from_axis_angle(dir, turn * k) * pole;
    }
    let least = (l1 * l1 + l2 * l2 - 2.0 * l1 * l2 * 0.90).max(0.0).sqrt();
    let (knee, end) = bent(from, g.end.at, l1, l2, least, pole);
    j.turn[thigh] = onto(b.thigh_way[k], Vec3::Z, knee - from, pole);
    j.turn[shin] = onto(b.shin_way[k], Vec3::Z, end - knee, pole);
    (j.at[shin], j.at[foot], j.turn[foot]) = (knee, end, g.end.turn);
    if b.has(toes) {
        let q = g.end.turn;
        let ahead = q * Vec3::Z;
        let level = onto(Vec3::Z, Vec3::Y, flat(ahead).normalize_or(ahead), Vec3::Y);
        let down = smooth(-ahead.y * 6.0);
        j.hang(b, toes, q.slerp(level, g.toes.clamp(0.0, 1.0) * down * (0.15 + 0.85 * rig.toes_bend(k))));
    }
}

/// A turn whose forward is `f` as near as `up` allows.
pub fn upright_facing(yaw: f32, up: Vec3) -> Quat {
    Quat::from_rotation_arc(Vec3::Y, up.normalize_or(Vec3::Y)) * Quat::from_rotation_y(yaw)
}
