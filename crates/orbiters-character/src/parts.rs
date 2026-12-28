//! Which of an avatar's meshes are shown.
use crate::format::{Character, Mesh};

impl Character {
    /// The meshes that are N4N0's own on this avatar (its small screen, its orb, what a 3D capture needs): in the game they are where
    /// N4N0 wants them, here they would float beside the wearer.
    pub fn n4n0_parts(&self) -> Vec<usize> {
        let s = &self.skeleton;
        let plain = |name: &str| name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect::<String>();
        let named = |name: &str| ["n4n0", "orbitersn4n0", "orbiterscapture", "orbitersorb", "orbbridge"].iter().any(|own| plain(name).starts_with(own));
        // (Bone 0 is the avatar itself, whatever it is called.)
        let mut ours: Vec<bool> = (0..s.len()).map(|b| b > 0 && named(&s.names[b])).collect();
        // Its orb has been called just that; so may be somebody's crystal ball.
        let has_ours = ours.contains(&true);
        for b in 1..s.len() {
            ours[b] = ours[b] || s.parent(b).is_some_and(|p| ours[p]) || (has_ours && plain(&s.names[b]) == "orb");
        }
        let painted = |m: &Mesh| !m.submeshes.is_empty() && m.submeshes.iter().all(|p| self.materials.get(p.material).is_some_and(|m| named(&m.name)));
        let all_ours = |m: &Mesh| !m.positions.is_empty() && !m.skin_bones.is_empty() && (m.skin_bones.iter().all(|b| ours[*b]) || painted(m));
        (0..self.meshes.len()).filter(|k| all_ours(&self.meshes[*k])).collect()
    }

    /// Nothing is seen of these meshes from now on. Their places stay, which others count by.
    pub fn leave_out(&mut self, meshes: &[usize]) {
        for k in meshes {
            if let Some(m) = self.meshes.get_mut(*k) {
                *m = Mesh { name: std::mem::take(&mut m.name), ..Mesh::default() };
            }
        }
        let gone = |at: &crate::format::ShapeAt| meshes.contains(&at.0);
        self.eyelids.iter_mut().chain(&mut self.visemes).for_each(|s| {
            let _ = s.take_if(|s| gone(s));
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::made_up::{Build, character};

    #[test]
    fn n4n0s_own_parts_are_found_by_what_they_hang_from() {
        let mut c = character(Build::HUMAN);
        assert!(c.n4n0_parts().is_empty());
        let mut s = c.skeleton.clone();
        let (mut names, mut parents) = (s.names.clone(), (0..s.len()).map(|b| s.parent(b).map_or(-1, |p| p as i32)).collect::<Vec<_>>());
        let root = names.len();
        names.extend(["N4N0 (menu)".into(), "Screen".into(), "N4N0's friend hat".into()]);
        parents.extend([0, root as i32, 0]);
        let grown = |v: &mut Vec<glam::Vec3>, with: glam::Vec3| v.extend([with; 3]);
        let (mut pos, mut rot, mut scale) = (s.local_pos.clone(), s.local_rot.clone(), s.rest_scale.clone());
        grown(&mut pos, glam::Vec3::ZERO);
        grown(&mut scale, glam::Vec3::ONE);
        rot.extend([glam::Quat::IDENTITY; 3]);
        s = crate::skeleton::Skeleton::new(names, parents, pos, rot, scale);
        c.skeleton = s;
        let mut screen = c.meshes[0].clone();
        screen.skin_bones.iter_mut().for_each(|b| *b = root + 1);
        // One that holds on to the wearer too is theirs.
        let mut shared = screen.clone();
        shared.skin_bones[0] = 1;
        c.meshes.extend([screen, shared]);
        let ours = c.meshes.len() - 2;
        assert_eq!(c.n4n0_parts(), [ours]);
        c.leave_out(&[ours]);
        // Known by what it is painted with too, wherever it hangs.
        let mut card = c.meshes[0].clone();
        card.submeshes.iter_mut().for_each(|p| p.material = c.materials.len());
        c.materials.push(crate::format::Material { name: "N4N0 model".into(), ..c.materials[0].clone() });
        c.meshes.push(card);
        assert_eq!(c.n4n0_parts(), [ours + 2]);
        c.leave_out(&[ours + 2]);
        assert!(c.meshes[ours].positions.is_empty() && !c.meshes[0].positions.is_empty() && c.n4n0_parts().is_empty());
    }
}
