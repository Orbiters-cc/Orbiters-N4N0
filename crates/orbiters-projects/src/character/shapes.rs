//! The blend shapes of an avatar that a person may set by hand: those that no face, voice or eyelid moves. The kept character has none of
//! them but those that are on ([`super::mesh`]); all of them are read from the project while somebody looks at them, and what one does is
//! worked out when it is wanted.
use super::*;
use crate::scene::model::BlendShape;
use orbiters_character::stage::bend::Moves;
use std::collections::BTreeMap;

/// How much of each shape a person wants, in hundredths, by the part ([`Part::key`]) and the shape's name.
pub type Set = BTreeMap<String, BTreeMap<String, u8>>;

/// One that can be set.
#[derive(Clone, Debug, PartialEq)]
pub struct Settable {
    /// The part it is of, by its key, and its place among [`Shapes::meshes`].
    pub part: String,
    pub mesh: usize,
    pub name: String,
    /// How much of it the avatar has in the game, 0 to 1.
    pub own: f32,
}

/// All of an avatar's, and the meshes they move.
#[derive(Default)]
pub struct Shapes {
    pub list: Vec<Settable>,
    /// As they are with none of these: what a face has on all the time is one of their shapes.
    pub(super) meshes: Vec<Mesh>,
    /// What each of the list is made of.
    pub(super) made_of: Vec<BlendShape>,
}

/// Reads them, beside whatever else runs. On a worker; a few seconds for a large avatar.
pub fn shapes(source: &Source, wearing: &Wearing, limits: &Limits) -> Result<Shapes> {
    let mut all = Shapes::default();
    read(source, wearing, &hurried(limits), None, Some(&mut all))?;
    limits.check("finishing the shapes")?;
    Ok(all)
}

/// How far a shape must move a corner of a mesh to be seen to do anything: some are only headings among the others (`===Bonus===`), a copy of the mesh that is as
/// good as where it was. (Of a real avatar those moved nothing by more than a 25 millionth of its size, and all others a thousandth.)
pub(super) fn least(m: &Mesh) -> f32 {
    let (low, high) = m.positions.iter().fold((Vec3::MAX, Vec3::MIN), |a, p| (a.0.min(*p), a.1.max(*p)));
    ((high - low).max_element() * 1e-5).max(0.)
}
pub(super) fn does(shape: &BlendShape, least: f32) -> bool {
    shape.frames.iter().any(|f| f.1.iter().any(|(_, by)| Vec3::from(*by).length() > least))
}

impl Shapes {
    /// Those of a part's mesh that can be set (by their places in what was read of it, and how much of each is on), the first of each name.
    pub(super) fn add(&mut self, part: &str, mesh: usize, offered: &[(usize, f32)], model: Arc<crate::scene::model::ModelMesh>) {
        let mut names = std::collections::HashSet::new();
        let offered: Vec<_> = offered.iter().filter(|(i, _)| names.insert(model.blend_shapes[*i].name.clone())).copied().collect();
        // (The rest of what was read is let go of here: there can be hundreds of megabytes of it.)
        let mut shapes: Vec<Option<BlendShape>> = match Arc::try_unwrap(model) {
            Ok(m) => m.blend_shapes.into_iter().map(Some).collect(),
            Err(m) => m.blend_shapes.iter().enumerate().map(|(i, s)| offered.iter().any(|o| o.0 == i).then(|| BlendShape { name: s.name.clone(), frames: s.frames.clone(), default_weight: s.default_weight })).collect(),
        };
        for (i, own) in offered {
            let Some(shape) = shapes[i].take() else { continue };
            self.list.push(Settable { part: part.into(), mesh, name: shape.name.clone(), own });
            self.made_of.push(shape);
        }
    }

    /// These, of such meshes: each with what it is made of.
    pub fn new(meshes: Vec<Mesh>, shapes: Vec<(Settable, BlendShape)>) -> Self {
        let (list, made_of) = shapes.into_iter().unzip();
        Self { list, meshes, made_of }
    }

    /// The mesh this one of the list moves.
    pub fn mesh_of(&self, i: usize) -> Option<&Mesh> {
        self.meshes.get(self.list.get(i)?.mesh)
    }

    /// What this one of the list does to its mesh, with so much of each of the others on: exactly, where so much of it is on (`at`). On a
    /// worker.
    pub fn moves(&self, i: usize, on: &dyn Fn(usize) -> f32, at: f32, limits: &Limits) -> Result<Vec<Moves>> {
        let (one, made_of) = (self.list.get(i).context("no such shape")?, &self.made_of);
        let mut m = self.meshes[one.mesh].clone();
        for (k, other) in self.list.iter().enumerate().filter(|(k, o)| *k != i && o.mesh == one.mesh) {
            let weight = on(k);
            if weight != 0. {
                let offsets = mesh::offsets(&made_of[k], weight, &m);
                m.shapes.push(Shape { name: other.name.clone(), weight, offsets });
            }
        }
        // (The last one turns the surface from where all the others have left it.)
        let at = if at == 0. { 1. } else { at };
        let offsets = mesh::offsets(&made_of[i], at, &m);
        m.shapes.push(Shape { name: one.name.clone(), weight: at, offsets });
        let mut all = [m];
        mesh::shape_normals(&mut all, &[0], limits)?;
        let [mut m] = all;
        let it = m.shapes.pop().map(|s| s.offsets).unwrap_or_default();
        for s in &m.shapes {
            for (v, p, n) in &s.offsets {
                m.positions[*v as usize] += *p * s.weight;
                m.normals[*v as usize] += *n * s.weight;
            }
        }
        Ok(it.into_iter().map(|(v, by, turn)| Moves { corner: v, at: m.positions[v as usize], normal: m.normals[v as usize], by, turn }).collect())
    }
}
