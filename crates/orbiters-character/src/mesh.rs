//! An avatar's meshes as the graphics card takes them: one list of corners and one of indices for all of them, and what
//! the face's blend shapes move.
use crate::face::Faces;
use crate::format::{Alpha, Character, ShapeAt};
use crate::measure::Missing;
use crate::rig::Shaped;
use crate::skeleton::Skeleton;
use glam::{Mat4, Vec3};
use std::collections::HashMap;

/// 56 bytes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    /// Metres, as the avatar stands in its scene, the soles at 0.
    pub pos: [f32; 3],
    /// Its place in the list of corners the face moves, plus one; 0 for one it does not.
    pub slot: u32,
    pub normal: [i16; 4],
    /// w is the bitangent's sign; all zero where the mesh has none.
    pub tangent: [i16; 4],
    /// v runs down, as pictures do.
    pub uv: [f32; 2],
    /// In [`Model::binds`].
    pub joints: [u16; 4],
    pub weights: [u16; 4],
}

/// Pieces are drawn by this: those one can see through last, after the soft ones.
pub(crate) fn turn(a: Alpha) -> (bool, bool) {
    (a.through(), a != Alpha::Soft)
}

/// Triangles of one material.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub first: u32,
    pub count: u32,
    pub material: usize,
    /// Of which of the avatar's meshes.
    pub mesh: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Those one can see through last, after the soft ones.
    pub pieces: Vec<Piece>,
    /// Every mesh's bones one after another, and what takes [`Vertex::pos`] into each bone's space.
    pub binds: Vec<(usize, Mat4)>,
    pub morphs: Morphs,
    /// By mesh of the avatar: where its corners are; none of one that is not here.
    pub laid: Vec<Option<Laid>>,
}

/// Where a mesh of the avatar is among the corners, and what takes its own places there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Laid {
    /// Of its corners, which follow each other as its own do, and how many those are.
    pub first: u32,
    pub corners: u32,
    /// Of its bones, in [`Model::binds`].
    pub bones: u16,
    pub at: Mat4,
}

/// The blend shapes a face uses, and only the corners they move.
#[derive(Clone, Debug, Default)]
pub struct Morphs {
    /// How many corners move.
    pub slots: usize,
    shapes: HashMap<ShapeAt, Vec<(u32, Vec3, Vec3)>>,
}

impl Morphs {
    /// How far the shapes, each alone and in full, move each corner of the list: the least and the most.
    pub fn farthest(&self) -> Vec<[Vec3; 2]> {
        let mut out = vec![[Vec3::ZERO; 2]; self.slots];
        for (slot, p, _) in self.shapes.values().flatten() {
            let o = &mut out[*slot as usize];
            *o = [o[0].min(*p), o[1].max(*p)];
        }
        out
    }

    /// Which corners a shape moves, and how far at 1.
    pub(crate) fn of(&self, shape: &ShapeAt) -> Option<&Vec<(u32, Vec3, Vec3)>> {
        self.shapes.get(shape)
    }

    /// Offsets of place and normal for every corner that moves, as four floats each.
    pub fn fill(&self, shaped: &[Shaped], out: &mut Vec<[[f32; 4]; 2]>) {
        out.clear();
        out.resize(self.slots, [[0.0; 4]; 2]);
        for (s, w) in shaped {
            for (slot, p, n) in self.shapes.get(s).into_iter().flatten() {
                let o = &mut out[*slot as usize];
                for (k, v) in [p, n].into_iter().enumerate() {
                    for (a, b) in o[k].iter_mut().zip(v.to_array()) {
                        *a += b * w;
                    }
                }
            }
        }
    }
}

pub(crate) fn snorm(v: Vec3, w: f32) -> [i16; 4] {
    let i = |x: f32| (x.clamp(-1.0, 1.0) * 32767.0).round() as i16;
    [i(v.x), i(v.y), i(v.z), i(w)]
}

impl Model {
    /// `floor` is how high the soles are above the avatar's own origin, metres.
    pub fn new(c: &Character, s: &Skeleton, faces: &Faces, floor: f32) -> Result<Self, Missing> {
        Self::but(c, s, faces, floor, &[])
    }

    /// The same with nothing of the meshes that are `true` in `without`.
    pub fn but(c: &Character, s: &Skeleton, faces: &Faces, floor: f32, without: &[bool]) -> Result<Self, Missing> {
        let mut out = Self::default();
        let mut used: HashMap<ShapeAt, Vec<(u32, Vec3, Vec3)>> = faces.used().map(|s| (s, vec![])).collect();
        let needed = faces.needed(c);
        out.laid = vec![None; c.meshes.len()];
        for (k, mesh) in c.meshes.iter().enumerate() {
            let first = out.vertices.len() as u32;
            let base = out.binds.len();
            if without.get(k) == Some(&true) || mesh.positions.is_empty() || mesh.skin_bones.is_empty() || base + mesh.skin_bones.len() > usize::from(u16::MAX) {
                continue;
            }
            // The mesh as the bone that holds most of it shows it: standing, in metres, whatever its file has.
            let mut held = vec![0.0f32; mesh.skin_bones.len()];
            for (j, w) in mesh.joints.iter().flatten().zip(mesh.weights.iter().flatten()) {
                held[*j as usize] += w;
            }
            let most = (0..held.len()).max_by(|a, b| held[*a].total_cmp(&held[*b])).unwrap_or(0);
            let m = Mat4::from_translation(Vec3::Y * -floor) * s.world[mesh.skin_bones[most]] * mesh.bind_poses[most];
            let m = if m.is_finite() && m.determinant().abs() > 1e-18 { m } else { Mat4::IDENTITY };
            let back = m.inverse();
            out.laid[k] = Some(Laid { first, corners: mesh.positions.len() as u32, bones: base as u16, at: m });
            out.binds.extend(mesh.skin_bones.iter().zip(&mesh.bind_poses).map(|(b, bind)| (*b, *bind * back)));

            let (mut at, mut normals) = (mesh.positions.clone(), mesh.normals.clone());
            for (_, shape) in mesh.shapes.iter().enumerate().filter(|(i, x)| x.weight != 0.0 && needed.contains(&(k, *i))) {
                for (v, p, n) in &shape.offsets {
                    at[*v as usize] += *p * shape.weight;
                    normals[*v as usize] += *n * shape.weight;
                }
            }
            for v in 0..at.len() {
                let mut weights = mesh.weights[v].map(|w| if w.is_finite() { w.max(0.0) } else { 0.0 });
                let all: f32 = weights.iter().sum();
                if all <= 1e-6 {
                    weights = [1.0, 0.0, 0.0, 0.0];
                } else {
                    weights = weights.map(|w| w / all);
                }
                let t = mesh.tangents.get(v).copied().unwrap_or_default();
                let tangent = m.transform_vector3(t.truncate()).normalize_or_zero();
                let pos = m.transform_point3(at[v]);
                out.vertices.push(Vertex {
                    pos: if pos.is_finite() { pos.to_array() } else { [0.0; 3] },
                    slot: 0,
                    normal: snorm(m.transform_vector3(normals[v]).normalize_or(Vec3::Y), 0.0),
                    tangent: if tangent == Vec3::ZERO { [0; 4] } else { snorm(tangent, if t.w < 0.0 { -1.0 } else { 1.0 }) },
                    uv: [mesh.uvs[v].x, 1.0 - mesh.uvs[v].y],
                    joints: mesh.joints[v].map(|j| base as u16 + j),
                    weights: weights.map(|w| (w * 65535.0).round() as u16),
                });
            }
            for (i, shape) in mesh.shapes.iter().enumerate() {
                let Some(list) = used.get_mut(&(k, i)) else { continue };
                for (v, p, n) in &shape.offsets {
                    let vertex = &mut out.vertices[(first + v) as usize];
                    if vertex.slot == 0 {
                        out.morphs.slots += 1;
                        vertex.slot = out.morphs.slots as u32;
                    }
                    // (A mesh in centimetres, or an avatar made larger: its normals are one long whatever it is, and what turns them with them.)
                    let long = m.transform_vector3(mesh.normals[*v as usize].normalize_or(Vec3::Y)).length();
                    let long = if (long - 1.0).abs() < 1e-3 || !(1e-6..1e6).contains(&long) { 1.0 } else { long };
                    let sound = |v: Vec3| if v.is_finite() { v } else { Vec3::ZERO };
                    list.push((vertex.slot - 1, sound(m.transform_vector3(*p)), sound(m.transform_vector3(*n) / long)));
                }
            }
            let start = out.indices.len() as u32;
            out.indices.extend(mesh.indices.iter().map(|i| first + i));
            if m.determinant() < 0.0 {
                out.indices[start as usize..].chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
            }
            out.pieces.extend(mesh.submeshes.iter().filter(|x| x.count >= 3).map(|x| Piece {
                first: start + x.first,
                count: x.count - x.count % 3,
                material: x.material,
                mesh: k,
            }));
        }
        if out.pieces.is_empty() {
            return Err(Missing::Mesh);
        }
        out.pieces.sort_by_key(|p| turn(c.materials[p.material].alpha));
        out.morphs.shapes = used;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up::{Build, character};
    use crate::rig::Rig;

    /// Nothing of a mesh that is off is made, and the others keep their numbers.
    #[test]
    fn a_mesh_that_is_off_is_left_out() {
        let mut c = character(Build::HUMAN);
        let twice = c.meshes[0].clone();
        c.meshes.insert(0, twice);
        let (rig, s) = Rig::new(&c).unwrap();
        let all = Model::new(&c, &s, &rig.faces, rig.floor).unwrap();
        let some = Model::but(&c, &s, &rig.faces, rig.floor, &[true]).unwrap();
        assert_eq!(all.vertices.len() - some.vertices.len(), c.meshes[0].positions.len());
        assert_eq!(all.indices.len() - some.indices.len(), c.meshes[0].indices.len());
        assert!(some.pieces.iter().all(|p| p.mesh > 0) && all.pieces.iter().any(|p| p.mesh == 0));
    }
}
