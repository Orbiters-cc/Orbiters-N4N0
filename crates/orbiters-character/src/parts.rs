//! Which of an avatar's meshes are shown.
use crate::format::{Character, Mesh};
use serde::{Deserialize, Serialize};

/// One of the avatar's meshes, as a person can switch it on and off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub name: String,
    /// What it is remembered by: its name, and which of those of the same name it is.
    pub key: String,
    /// It is on unless a person says otherwise: as in the game, as far as is known, but for what starts off
    /// ([`Character::start_off`]).
    pub worn: bool,
    pub is: Is,
    /// It is there as the person set the avatar's own menu so: it does not start off.
    #[serde(default)]
    pub told: bool,
}

/// How an avatar stands there beside what it is: its meshes that are off, and what of it hangs still.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Looks {
    pub hidden: Vec<bool>,
    pub still: crate::swings::Still,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Is {
    /// Read: this mesh of the character.
    Read(usize),
    /// Only known by name: it is off, and is read when somebody wants it.
    Named,
    /// Its mesh could not be read.
    Unreadable,
}

impl Part {
    pub fn mesh(&self) -> Option<usize> {
        match self.is {
            Is::Read(mesh) => Some(mesh),
            _ => None,
        }
    }
}

/// The key of a part of this name, after `same` others of it.
pub fn key(name: &str, same: usize) -> String {
    if same == 0 { name.into() } else { format!("{name}#{}", same + 1) }
}

/// One can see something of it.
fn is_seen(m: &Mesh) -> bool {
    m.submeshes.iter().any(|s| s.count >= 3)
}

fn plain(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// A bone or a material N4N0 itself put on an avatar.
pub fn is_named_ours(name: &str) -> bool {
    let name = plain(name);
    ["n4n0", "orbitersn4n0", "orbiterscapture", "orbitersorb", "orbbridge"].iter().any(|own| name.starts_with(own))
}

impl Character {
    /// Its parts, of a character that comes without a list of them: all that can be seen.
    pub fn parts(&self) -> Vec<Part> {
        let mut parts: Vec<Part> = vec![];
        for (mesh, m) in self.meshes.iter().enumerate().filter(|(_, m)| is_seen(m)) {
            let same = parts.iter().filter(|p| p.name == m.name).count();
            parts.push(Part { name: m.name.clone(), key: key(&m.name, same), worn: true, is: Is::Read(mesh), told: false });
        }
        parts
    }

    /// Without those of which nothing is left to see.
    pub fn only_seen(&self, mut parts: Vec<Part>) -> Vec<Part> {
        parts.retain(|p| p.mesh().is_none_or(|m| self.meshes.get(m).is_some_and(is_seen)));
        parts
    }

    /// The bones N4N0 itself put on this avatar, and all below them.
    pub fn n4n0_bones(&self) -> Vec<bool> {
        let s = &self.skeleton;
        // (Bone 0 is the avatar itself, whatever it is called.)
        let mut ours: Vec<bool> = (0..s.len()).map(|b| b > 0 && is_named_ours(&s.names[b])).collect();
        // Its orb has been called just that; so may be somebody's crystal ball.
        let has_ours = ours.contains(&true);
        for b in 1..s.len() {
            ours[b] = ours[b] || s.parent(b).is_some_and(|p| ours[p]) || (has_ours && plain(&s.names[b]) == "orb");
        }
        ours
    }

    /// The meshes that are N4N0's own on this avatar (its small screen, its orb, what a 3D capture needs): in the game they are where
    /// N4N0 wants them, here they would float beside the wearer.
    pub fn n4n0_parts(&self) -> Vec<usize> {
        let ours = self.n4n0_bones();
        let painted = |m: &Mesh| !m.submeshes.is_empty() && m.submeshes.iter().all(|p| self.materials.get(p.material).is_some_and(|m| is_named_ours(&m.name)));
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
