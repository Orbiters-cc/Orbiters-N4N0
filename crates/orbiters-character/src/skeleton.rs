//! The transforms of the avatar, as Unity has them: left-handed, +Y up, +Z forward, metres.
use glam::{Mat3, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Every transform under the avatar, parents before children. Bone 0 is the avatar's own object: its local transform is
/// where the avatar stands on the stage (root motion).
///
/// `rest_*` is the pose saved in the scene and never changes. `local_*` is the pose of this moment: the animation
/// writes it whole every step, then the PhysBones write over the bones they own. `world` and `world_rot` follow
/// `local_*` only after `update_world` or `update_from`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Skeleton {
    pub names: Vec<String>,
    /// -1 for bone 0.
    pub parents: Vec<i32>,
    pub rest_pos: Vec<Vec3>,
    pub rest_rot: Vec<Quat>,
    pub rest_scale: Vec<Vec3>,
    pub local_pos: Vec<Vec3>,
    pub local_rot: Vec<Quat>,
    pub local_scale: Vec<Vec3>,
    pub world: Vec<Mat4>,
    /// The product of the local rotations alone, without scale.
    pub world_rot: Vec<Quat>,
    /// The last bone under each, once it has been asked for; and which bones a change reaches, while it spreads.
    #[serde(skip)]
    last: Vec<u32>,
    #[serde(skip)]
    reached: Vec<bool>,
}

impl Skeleton {
    pub fn new(names: Vec<String>, parents: Vec<i32>, pos: Vec<Vec3>, rot: Vec<Quat>, scale: Vec<Vec3>) -> Self {
        let n = names.len();
        assert!(parents.iter().enumerate().all(|(i, &p)| p < i as i32), "parents come before children");
        let mut s = Self {
            names,
            parents,
            rest_pos: pos.clone(),
            rest_rot: rot.clone(),
            rest_scale: scale.clone(),
            local_pos: pos,
            local_rot: rot,
            local_scale: scale,
            world: vec![Mat4::IDENTITY; n],
            world_rot: vec![Quat::IDENTITY; n],
            last: vec![],
            reached: vec![],
        };
        s.update_world();
        s
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    pub fn parent(&self, i: usize) -> Option<usize> {
        usize::try_from(self.parents[i]).ok()
    }

    pub fn children(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        (i + 1..self.len()).filter(move |&c| self.parents[c] == i as i32)
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    /// Is `i` the bone `root` or anywhere under it?
    pub fn under(&self, mut i: usize, root: usize) -> bool {
        loop {
            if i == root {
                return true;
            }
            match self.parent(i) {
                Some(p) => i = p,
                None => return false,
            }
        }
    }

    /// Back to the scene's own pose.
    pub fn reset_pose(&mut self) {
        self.local_pos.copy_from_slice(&self.rest_pos);
        self.local_rot.copy_from_slice(&self.rest_rot);
        self.local_scale.copy_from_slice(&self.rest_scale);
    }

    pub fn local(&self, i: usize) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.local_scale[i], self.local_rot[i], self.local_pos[i])
    }

    fn update_one(&mut self, i: usize) {
        let l = self.local(i);
        match self.parent(i) {
            Some(p) => {
                self.world[i] = self.world[p] * l;
                self.world_rot[i] = (self.world_rot[p] * self.local_rot[i]).normalize();
            }
            None => {
                self.world[i] = l;
                self.world_rot[i] = self.local_rot[i];
            }
        }
    }

    pub fn update_world(&mut self) {
        for i in 0..self.len() {
            self.update_one(i);
        }
    }

    /// World matrices of `root` and everything under it, after its local pose changed.
    pub fn update_from(&mut self, root: usize) {
        if self.last.len() != self.len() {
            self.last = (0..self.len() as u32).collect();
            for i in (1..self.len()).rev() {
                let p = self.parents[i] as usize;
                self.last[p] = self.last[p].max(self.last[i]);
            }
            self.reached = vec![false; self.len()];
        }
        self.update_one(root);
        let last = self.last[root] as usize;
        self.reached[root] = true;
        for i in root + 1..=last {
            // A parent before `root` was not reached; what an earlier call left there is not looked at.
            let p = self.parents[i] as usize;
            self.reached[i] = p >= root && self.reached[p];
            if self.reached[i] {
                self.update_one(i);
            }
        }
    }

    pub fn world_pos(&self, i: usize) -> Vec3 {
        self.world[i].w_axis.truncate()
    }

    /// Lossy scale, as Unity's `lossyScale`.
    pub fn world_scale(&self, i: usize) -> Vec3 {
        let m = Mat3::from_mat4(self.world[i]);
        Vec3::new(m.x_axis.length(), m.y_axis.length(), m.z_axis.length())
    }

    /// Turns bone `i` so that its world rotation is `q`, and updates what hangs from it.
    pub fn set_world_rot(&mut self, i: usize, q: Quat) {
        let p = self.parent(i).map_or(Quat::IDENTITY, |p| self.world_rot[p]);
        self.local_rot[i] = (p.inverse() * q).normalize();
        self.update_from(i);
    }
}
