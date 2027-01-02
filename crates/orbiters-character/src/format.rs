//! An avatar as Home shows it. Unity's axes throughout: left-handed, +Y up, +Z ahead, metres; textures' first row is the
//! top one and v goes up, as in Unity.
//!
//! Written by `orbiters-projects` from a project's files into the app's cache, read by the window. Anything a project does
//! not say, or says in a way we cannot read, is left out and named in [`Character::left_out`]: the avatar still shows.

use crate::physdata::{ColliderSettings, PhysBoneSettings};
use crate::skeleton::Skeleton;
use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// Of the file: one more whenever a field changes. A file of another version is made again.
pub const VERSION: u32 = 3;
const MAGIC: &[u8; 8] = b"ORBCHAR\0";
/// The most a file may hold.
pub const MOST_BYTES: usize = 512 << 20;

/// Unity's humanoid bones that an animation uses. `L` and `R` are the avatar's own left and right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum HumanBone {
    Hips,
    Spine,
    Chest,
    UpperChest,
    Neck,
    Head,
    Jaw,
    EyeL,
    EyeR,
    ShoulderL,
    UpperArmL,
    LowerArmL,
    HandL,
    ShoulderR,
    UpperArmR,
    LowerArmR,
    HandR,
    UpperLegL,
    LowerLegL,
    FootL,
    ToesL,
    UpperLegR,
    LowerLegR,
    FootR,
    ToesR,
    /// Finger 0 thumb to 4 little; joint 0 nearest the palm to 2.
    FingerL(u8, u8),
    FingerR(u8, u8),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Mesh {
    pub name: String,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    /// xyz and the bitangent's sign; empty when no material of it has a normal picture.
    pub tangents: Vec<Vec4>,
    pub uvs: Vec<Vec2>,
    /// Indices in `skin_bones`, and weights that sum to one. A mesh without a skin hangs from one bone at weight one.
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    /// Skeleton bones the mesh hangs from, and its bind poses.
    pub skin_bones: Vec<usize>,
    pub bind_poses: Vec<Mat4>,
    pub indices: Vec<u32>,
    pub submeshes: Vec<Submesh>,
    pub shapes: Vec<Shape>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Submesh {
    pub first: u32,
    pub count: u32,
    /// An index in [`Character::materials`].
    pub material: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Shape {
    pub name: String,
    /// (vertex, position offset, normal offset) at weight 1.
    pub offsets: Vec<(u32, Vec3, Vec3)>,
    /// The project's own weight, 0 to 1: part of the avatar's look, always applied.
    pub weight: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Alpha {
    #[default]
    Opaque,
    Cutout,
    Blend,
    /// Light laid over what is behind: black is nothing.
    Add,
    /// The same, less where it is bright behind.
    Screen,
    /// What is behind times its colour, and twice that: white, or the middle grey, is nothing.
    Multiply,
    Twice,
    /// Seen through like `Blend`, and what lies behind it is hidden from all that is drawn after: hair with soft ends, a glint over an eye.
    Soft,
}

impl Alpha {
    /// What is behind it is seen through it.
    pub fn through(self) -> bool {
        !matches!(self, Self::Opaque | Self::Cutout)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cull {
    #[default]
    Back,
    Front,
    Off,
}

/// Where a material shows: what is written on a body is there twice, one of them the other way about for a mirror.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Seen {
    #[default]
    Everywhere,
    /// Everywhere but in a mirror.
    Plainly,
    Mirrored,
}
impl Seen {
    pub fn shows(self, mirrored: bool) -> bool {
        match self {
            Seen::Everywhere => true,
            Seen::Plainly => !mirrored,
            Seen::Mirrored => mirrored,
        }
    }
}

/// How a material takes the light, as in a project's preview.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shading {
    #[default]
    Lit,
    /// Two bands, the shadowed one tinted by `shade`.
    Toon,
    /// Lit evenly whichever way it faces.
    Flat,
    Unlit,
}

/// How a rim's colour is laid on the surface's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RimBlend {
    #[default]
    Add,
    Replace,
    Multiply,
    /// The surface's own and its product with the rim's.
    Mixed,
    Screen,
    /// Nothing by itself: its picture is a ball (a matcap), seen where a surface faces the same way, and it colours the rim after it.
    Ball,
}

/// The most rims a material has.
pub const RIMS: usize = 2;
/// The most there are of them with the ball of one.
pub const LAID: usize = RIMS + 1;

/// Light a toon shader lays along the edges as one sees them. How much there is of it is a ramp over a measure of the surface: 0 where it
/// is seen from the side and 1 where it faces the eye, or the other way round, to a power.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rim {
    /// Linear RGB, may be brighter than white; how much of it is laid at most.
    pub color: [f32; 4],
    /// Times that colour, and times how much.
    pub picture: Option<usize>,
    pub blend: RimBlend,
    /// How much its colour is multiplied by the surface's.
    pub of_base: f32,
    /// How much of it takes the light with the surface, and how strongly it glows by itself.
    pub laid: f32,
    pub glow: f32,
    /// The measure is 1 at the edge.
    pub outward: bool,
    pub power: f32,
    /// Where on the measure it begins and where it is whole.
    pub begins: f32,
    pub whole: f32,
    /// The ramp is an S and not a line.
    pub smooth: bool,
    /// How much it counts whether the key light gets there; where on that measure (0 turned away, 1 towards it) it begins and is whole.
    pub light: [f32; 3],
}

/// The fields and their meaning are `orbiters_projects::preview::Material`'s; pictures are indices in
/// [`Character::pictures`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Material {
    pub name: String,
    /// sRGB, straight alpha.
    pub color: [f32; 4],
    pub picture: Option<usize>,
    pub tiling: [f32; 2],
    pub offset: [f32; 2],
    pub alpha: Alpha,
    pub cutoff: f32,
    pub cull: Cull,
    pub shading: Shading,
    pub metallic: f32,
    /// Perceptual, Unity's slider.
    pub smoothness: f32,
    /// Linear: R metallic, G smoothness, B reflection mask, A specular mask.
    pub surface_picture: Option<usize>,
    pub normal_picture: Option<usize>,
    pub normal_scale: f32,
    /// Linear RGB, HDR.
    pub emission: [f32; 3],
    pub emission_picture: Option<usize>,
    pub shade: [f32; 3],
    pub shade_border: f32,
    pub shade_blur: f32,
    /// (Only what is made up here has one: no file says it.)
    #[serde(skip)]
    pub seen: Seen,
    /// How much of what is behind the whole body shows through it, 0 to 1; nothing of its own insides does. (The same.)
    #[serde(skip)]
    pub clear: f32,
    /// At most [`RIMS`], and the ball of one before it.
    pub rims: Vec<Rim>,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            name: String::new(),
            color: [1.0; 4],
            picture: None,
            tiling: [1.0; 2],
            offset: [0.0; 2],
            alpha: Alpha::Opaque,
            cutoff: 0.5,
            cull: Cull::Back,
            shading: Shading::Lit,
            metallic: 0.0,
            smoothness: 0.0,
            surface_picture: None,
            normal_picture: None,
            normal_scale: 1.0,
            emission: [0.0; 3],
            emission_picture: None,
            shade: [0.7; 3],
            shade_border: 0.5,
            shade_blur: 0.1,
            seen: Seen::Everywhere,
            clear: 0.0,
            rims: vec![],
        }
    }
}

impl Material {
    /// Its rims, each with the ball that colours it.
    pub fn laid(&self) -> impl Iterator<Item = (&Rim, Option<&Rim>)> + '_ {
        let ball = |i: usize| self.rims.get(i.checked_sub(1)?).filter(|b| b.blend == RimBlend::Ball);
        self.rims.iter().enumerate().filter(|(_, r)| r.blend != RimBlend::Ball).map(move |(i, r)| (r, ball(i)))
    }

    /// Every picture it shows.
    pub fn pictures(&self) -> impl Iterator<Item = usize> + '_ {
        [self.picture, self.normal_picture, self.surface_picture, self.emission_picture].into_iter().chain(self.rims.iter().map(|r| r.picture)).flatten()
    }
}

/// A material's picture, no larger than the avatar is ever drawn.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Data stored as they are (normals, metallic and smoothness), not sRGB colours.
    pub linear: bool,
    /// A PNG or JPEG file, or a JPEG with its fourth numbers beside it (`packed::pictures`).
    #[serde(with = "crate::bytes")]
    pub data: Vec<u8>,
}

/// Local rotations of the (left, right) eye bones.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EyeLook {
    pub left_eye: Option<usize>,
    pub right_eye: Option<usize>,
    pub straight: (Quat, Quat),
    pub up: (Quat, Quat),
    pub down: (Quat, Quat),
    pub left: (Quat, Quat),
    pub right: (Quat, Quat),
}

/// A blend shape: (mesh, shape).
pub type ShapeAt = (usize, usize);

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Character {
    pub name: String,
    /// VRChat's id of it, `avtr_…`.
    pub avatar_id: String,
    pub skeleton: Skeleton,
    pub humanoid: Vec<(HumanBone, usize)>,
    pub meshes: Vec<Mesh>,
    pub materials: Vec<Material>,
    pub pictures: Vec<Picture>,
    pub phys_bones: Vec<PhysBoneSettings>,
    pub colliders: Vec<ColliderSettings>,
    /// The descriptor's view position.
    pub view_position: Vec3,
    pub eye_look: Option<EyeLook>,
    /// Blink, looking up, looking down.
    pub eyelids: [Option<ShapeAt>; 3],
    /// VRChat's fifteen visemes: sil, PP, FF, TH, DD, kk, CH, SS, nn, RR, aa, E, ih, oh, ou.
    pub visemes: Vec<Option<ShapeAt>>,
    /// What could not be read, each a short line for the log.
    pub left_out: Vec<String>,
}

impl Character {
    pub fn bone(&self, b: HumanBone) -> Option<usize> {
        self.humanoid.iter().find(|(h, _)| *h == b).map(|(_, i)| *i)
    }

    pub fn write(&self) -> anyhow::Result<Vec<u8>> {
        let mut out = MAGIC.to_vec();
        out.extend(VERSION.to_le_bytes());
        Ok(postcard::to_extend(self, out)?)
    }

    /// Fails on another version's file, and on one that does not hold together: every index in it is good after this.
    pub fn read(bytes: &[u8]) -> anyhow::Result<Self> {
        anyhow::ensure!(bytes.len() <= MOST_BYTES, "too large");
        let body = bytes.strip_prefix(MAGIC).ok_or_else(|| anyhow::anyhow!("not a character"))?;
        let (version, body) = body.split_first_chunk::<4>().ok_or_else(|| anyhow::anyhow!("cut short"))?;
        anyhow::ensure!(u32::from_le_bytes(*version) == VERSION, "of another version");
        let c: Self = postcard::from_bytes(body)?;
        c.check()?;
        Ok(c)
    }

    /// Does every index point at something?
    pub fn check(&self) -> anyhow::Result<()> {
        let s = &self.skeleton;
        let n = s.names.len();
        anyhow::ensure!(n > 0 && s.parents.len() == n, "no skeleton");
        anyhow::ensure!([s.rest_pos.len(), s.local_pos.len(), s.rest_scale.len(), s.local_scale.len(), s.rest_rot.len(), s.local_rot.len(), s.world.len(), s.world_rot.len()].iter().all(|l| *l == n), "a skeleton of uneven lists");
        anyhow::ensure!(s.parents.iter().enumerate().all(|(i, p)| if i == 0 { *p == -1 } else { *p >= 0 && *p < i as i32 }), "a skeleton out of order");
        anyhow::ensure!(self.humanoid.iter().all(|(_, b)| *b < n), "a bone outside the skeleton");
        for m in &self.meshes {
            let v = m.positions.len();
            anyhow::ensure!(m.normals.len() == v && m.uvs.len() == v && m.joints.len() == v && m.weights.len() == v && (m.tangents.is_empty() || m.tangents.len() == v), "{}: uneven lists", m.name);
            anyhow::ensure!(m.indices.iter().all(|i| (*i as usize) < v), "{}: a corner outside", m.name);
            anyhow::ensure!(m.bind_poses.len() == m.skin_bones.len() && m.skin_bones.iter().all(|b| *b < n), "{}: a bone outside", m.name);
            anyhow::ensure!(m.joints.iter().flatten().all(|j| (*j as usize) < m.skin_bones.len()), "{}: a joint outside", m.name);
            anyhow::ensure!(m.submeshes.iter().all(|x| u64::from(x.first) + u64::from(x.count) <= m.indices.len() as u64 && x.material < self.materials.len()), "{}: a submesh outside", m.name);
            anyhow::ensure!(m.shapes.iter().flat_map(|x| &x.offsets).all(|o| (o.0 as usize) < v), "{}: a shape outside", m.name);
        }
        for m in &self.materials {
            anyhow::ensure!(m.rims.len() <= LAID && m.laid().count() <= RIMS, "{}: too many rims", m.name);
            anyhow::ensure!(m.pictures().all(|p| p < self.pictures.len()), "{}: a picture outside", m.name);
        }
        let shape = |s: &ShapeAt| self.meshes.get(s.0).is_some_and(|m| s.1 < m.shapes.len());
        anyhow::ensure!(self.eyelids.iter().chain(&self.visemes).flatten().all(shape), "a face's shape outside");
        anyhow::ensure!(self.eye_look.iter().flat_map(|e| [e.left_eye, e.right_eye]).flatten().all(|b| b < n), "an eye outside");
        anyhow::ensure!(self.colliders.iter().all(|c| c.root < n), "a collider outside");
        anyhow::ensure!(self.phys_bones.iter().all(|p| p.root < n && p.ignore.iter().all(|b| *b < n) && p.colliders.iter().all(|c| *c < self.colliders.len())), "a PhysBone outside");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small() -> Character {
        let skeleton = Skeleton::new(vec!["Paper".into(), "Hips".into()], vec![-1, 0], vec![Vec3::ZERO, Vec3::Y], vec![Quat::IDENTITY; 2], vec![Vec3::ONE; 2]);
        let mesh = Mesh {
            name: "Body".into(),
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            normals: vec![Vec3::Z; 3],
            uvs: vec![Vec2::ZERO; 3],
            joints: vec![[0; 4]; 3],
            weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
            skin_bones: vec![1],
            bind_poses: vec![Mat4::IDENTITY],
            indices: vec![0, 1, 2],
            submeshes: vec![Submesh { first: 0, count: 3, material: 0 }],
            ..Default::default()
        };
        Character { name: "Paper".into(), skeleton, humanoid: vec![(HumanBone::Hips, 1)], meshes: vec![mesh], materials: vec![Material::default()], ..Default::default() }
    }

    #[test]
    fn a_character_comes_back_as_it_was_written() {
        let c = Character::read(&small().write().unwrap()).unwrap();
        assert_eq!((c.name.as_str(), c.bone(HumanBone::Hips), c.meshes[0].indices.len()), ("Paper", Some(1), 3));
    }

    #[test]
    fn a_file_of_another_version_cut_short_or_with_a_wrong_index_is_refused() {
        let good = small().write().unwrap();
        let mut other = good.clone();
        other[8] ^= 1;
        assert!(Character::read(&other).is_err());
        assert!(Character::read(&good[..good.len() / 2]).is_err());
        let mut wrong = small();
        wrong.meshes[0].submeshes[0].material = 7;
        assert!(Character::read(&wrong.write().unwrap()).is_err());
    }
}
