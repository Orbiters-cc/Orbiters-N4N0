//! The avatar's body as few joints as the solver needs, as large as the person: which bones they are, how they hang from one
//! another while all stand neutral ([`crate::rig`]: straight, arms hanging, looking along +Z), and the way back into the skeleton.
use crate::rig::Rig;
use crate::skeleton::Skeleton;
use glam::{Mat4, Quat, Vec3};

pub const HIPS: usize = 0;
pub const UPPER: usize = 3;
pub const NECK: usize = 4;
pub const HEAD: usize = 5;
/// Shoulder, upper arm, forearm, hand, of the left (0) and the right (1).
pub const fn arm(k: usize) -> usize {
    6 + 4 * k
}
/// Thigh, shin, foot, toes.
pub const fn leg(k: usize) -> usize {
    14 + 4 * k
}
pub const JOINTS: usize = 22;

/// -1 the left, 1 the right.
pub fn side(k: usize) -> f32 {
    if k == 0 { -1.0 } else { 1.0 }
}

#[derive(Clone, Debug)]
pub struct Body {
    /// The bone of each joint, where the avatar has it.
    pub bone: [Option<usize>; JOINTS],
    /// The joint it hangs from, of those the avatar has.
    pub parent: [usize; JOINTS],
    /// From there to it, neutral, metres of the avatar's own size.
    own: [Vec3; JOINTS],
    /// The same as large as the person.
    pub off: [Vec3; JOINTS],
    /// The last joint of the trunk: arms and neck hang from it.
    pub chest: usize,
    /// Turns a joint's neutral turn into its bone's, and its parent's into that of the bone it hangs from.
    n: [Quat; JOINTS],
    pre: [Quat; JOINTS],
    /// The view point from the head's joint.
    own_view: Vec3,
    pub view: Vec3,
    /// The view point above the soles, and shoulder to palm, in the avatar's own size.
    pub own_eyes: f32,
    pub own_arm: f32,
    /// How much larger than its own size it is worn.
    pub scale: f32,
    /// The hips' height as it is worn: the unit the measures of [`crate::measure::Body`] count in.
    pub unit: f32,
    pub thigh_way: [Vec3; 2],
    pub shin_way: [Vec3; 2],
    /// The sole ahead of the ankle to the ball of the foot, and behind it.
    pub ball: f32,
    pub heel: f32,
    /// Where the hips' joint is above the soles, neutral, over the unit.
    hips_at: Vec3,
    /// Bones from the avatar's own object down to the one the hips hang from.
    above: Vec<usize>,
}

impl Body {
    /// The joint of the part of the body a tracker is for.
    pub fn part(&self, role: super::Role) -> usize {
        use super::Role::*;
        match role {
            Chest => self.chest,
            FootL | FootR => leg((role == FootR) as usize) + 2,
            KneeL | KneeR => leg((role == KneeR) as usize) + 1,
            ElbowL | ElbowR => arm((role == ElbowR) as usize) + 2,
            Waist | Other => HIPS,
        }
    }

    /// `rest` stands as the avatar was made.
    pub fn new(rig: &Rig, rest: &Skeleton) -> Self {
        let bone = rig.joints();
        let mut parent = [HIPS; JOINTS];
        let trunk = |i: usize| (1..i.min(HEAD)).rev().find(|&j| bone[j].is_some()).unwrap_or(HIPS);
        let chest = (1..=UPPER).rev().find(|&j| bone[j].is_some()).unwrap_or(HIPS);
        for (i, p) in parent.iter_mut().enumerate().skip(1) {
            *p = match i {
                1..=HEAD => trunk(i),
                _ if i < leg(0) => match (i - arm(0)) % 4 {
                    0 => chest,
                    1 if bone[i - 1].is_none() => chest,
                    _ => i - 1,
                },
                _ if (i - leg(0)).is_multiple_of(4) => HIPS,
                _ => i - 1,
            };
        }
        let (n, at) = rig.neutral();
        let (mut own, mut nn, mut pre) = ([Vec3::ZERO; JOINTS], [Quat::IDENTITY; JOINTS], [Quat::IDENTITY; JOINTS]);
        for i in 0..JOINTS {
            let Some(b) = bone[i] else { continue };
            nn[i] = n[b];
            if i == HIPS {
                continue;
            }
            let Some(h) = bone[parent[i]] else { continue };
            // What the bone it hangs from does to a point and to a turn on it, from how it rests to how it is neutral.
            let stood = n[h] * rest.world_rot[h].inverse();
            own[i] = stood * (at[b] - at[h]);
            pre[i] = stood * rest.parent(b).map_or(Quat::IDENTITY, |p| rest.world_rot[p]);
        }
        let hips = bone[HIPS].unwrap_or(0);
        let head = bone[HEAD].unwrap_or(0);
        let mut above = vec![];
        let mut p = rest.parent(hips);
        while let Some(b) = p {
            above.push(b);
            p = rest.parent(b);
        }
        above.reverse();
        let view = rig.view();
        let mut s = Self {
            bone,
            parent,
            own,
            off: own,
            chest,
            n: nn,
            pre,
            own_view: view - at[head],
            view: Vec3::ZERO,
            own_eyes: view.y,
            own_arm: rig.body.arm * rig.unit,
            scale: 1.0,
            unit: rig.unit,
            thigh_way: [0, 1].map(|k| rig.leg_ways(k)[0]),
            shin_way: [0, 1].map(|k| rig.leg_ways(k)[1]),
            ball: 0.0,
            heel: 0.0,
            hips_at: at[hips] / rig.unit,
            above,
        };
        s.resize(rig, 1.0);
        s
    }

    pub fn resize(&mut self, rig: &Rig, scale: f32) {
        self.scale = scale;
        self.unit = rig.unit * scale;
        self.off = self.own.map(|v| v * scale);
        self.view = self.own_view * scale;
        (self.ball, self.heel) = (rig.body.ball * self.unit, rig.body.heel * self.unit);
    }

    pub fn has(&self, i: usize) -> bool {
        self.bone[i].is_some()
    }

    /// Neutral, from the soles: where a joint is.
    pub fn stood(&self, i: usize) -> Vec3 {
        let mut at = self.hips_at * self.unit;
        let mut i = i;
        while i != HIPS {
            at += self.off[i];
            i = self.parent[i];
        }
        at
    }

    pub fn long(&self, i: usize) -> f32 {
        self.off[i].length()
    }
}

/// Where every joint is: its place, and its turn from neutral.
#[derive(Clone, Copy, Debug)]
pub struct Joints {
    pub at: [Vec3; JOINTS],
    pub turn: [Quat; JOINTS],
}

impl Default for Joints {
    fn default() -> Self {
        Self { at: [Vec3::ZERO; JOINTS], turn: [Quat::IDENTITY; JOINTS] }
    }
}

impl Joints {
    /// Hangs joint `i` from its parent, turned by `q`.
    pub fn hang(&mut self, b: &Body, i: usize, q: Quat) {
        let p = b.parent[i];
        self.at[i] = self.at[p] + self.turn[p] * b.off[i];
        self.turn[i] = q;
    }

    /// Into the skeleton: the avatar's own object under the hips and turned as they face, every bone the solver has no say in as it
    /// rests. The view point is exactly at `eyes` afterwards.
    pub fn write(&self, b: &Body, own_scale: Vec3, floor: f32, facing: f32, eyes: Vec3, s: &mut Skeleton) {
        s.reset_pose();
        let root = Quat::from_rotation_y(facing);
        s.local_scale[0] = own_scale * b.scale;
        s.local_rot[0] = root;
        s.local_pos[0] = Vec3::new(self.at[HIPS].x, -floor * b.scale, self.at[HIPS].z);
        for i in 1..JOINTS {
            if let Some(bone) = b.bone[i] {
                s.local_rot[bone] = ((self.turn[b.parent[i]] * b.pre[i]).inverse() * (self.turn[i] * b.n[i])).normalize();
            }
        }
        let Some(hips) = b.bone[HIPS] else { return };
        let (mut m, mut q) = (Mat4::IDENTITY, Quat::IDENTITY);
        for &a in &b.above {
            m *= s.local(a);
            q *= s.local_rot[a];
        }
        s.local_rot[hips] = (q.inverse() * self.turn[HIPS] * b.n[HIPS]).normalize();
        let back = m.inverse();
        s.local_pos[hips] = back.transform_point3(self.at[HIPS]);
        // Bones scaled more one way than another do not turn as rigid ones: what that costs shows at the feet, never at the eyes.
        let Some(head) = b.bone[HEAD] else { return };
        let mut chain = [0usize; 32];
        let (mut n, mut at) = (0, Some(head));
        while let Some(a) = at.filter(|a| *a != hips && n < chain.len()) {
            chain[n] = a;
            n += 1;
            at = s.parent(a);
        }
        let mut w = m * s.local(hips);
        for a in chain[..n].iter().rev() {
            w *= s.local(*a);
        }
        let there = w.w_axis.truncate();
        let want = eyes - self.turn[HEAD] * b.view;
        if (want - there).length_squared() > 1e-12 && (want - there).is_finite() {
            s.local_pos[hips] = back.transform_point3(self.at[HIPS] + want - there);
        }
    }
}
