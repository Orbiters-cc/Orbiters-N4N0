//! Everything of an avatar but its pictures, small: places and directions rounded far below what can be seen, and only the blend
//! shapes the engine moves.
use super::columns::{In, Out, Span, planes, unplanes, zag, zig};
use super::limits;
use crate::face::Faces;
use crate::format::*;
use crate::physdata::{ColliderSettings, PhysBoneSettings};
use crate::skeleton::Skeleton;
use anyhow::{Result, ensure};
use glam::{Mat4, Quat, Vec2, Vec3, vec2, vec3};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Longer than this to unpack: something is wrong with it.
const UNPACKS_FOR: Duration = Duration::from_secs(5);
/// Of a direction's two numbers, and of a weight.
const TWELVE: f32 = 4095.0;
/// Bytes a corner takes besides its place, its tangent and its place on a picture: direction, joints, weights.
const CORNER: usize = 2 * 2 + 4 * 2 + 4 * 2;
/// A shape's offset: the corner, then place and direction.
const OFFSET: usize = 3 + 6 * 2;

#[derive(Serialize, Deserialize)]
pub(super) struct Head {
    pub name: String,
    pub avatar_id: String,
    pub bones: Vec<Bone>,
    pub humanoid: Vec<(HumanBone, usize)>,
    pub meshes: Vec<MeshHead>,
    pub materials: Vec<Material>,
    pub pictures: Vec<PictureHead>,
    pub phys_bones: Vec<PhysBoneSettings>,
    pub colliders: Vec<ColliderSettings>,
    pub view_position: Vec3,
    pub eye_look: Option<EyeLook>,
    pub eyelids: [Option<ShapeAt>; 3],
    pub visemes: Vec<Option<ShapeAt>>,
}
#[derive(Serialize, Deserialize)]
pub(super) struct Bone {
    pub name: String,
    pub parent: i32,
    pub pos: Vec3,
    pub rot: Quat,
    pub scale: Vec3,
}
#[derive(Serialize, Deserialize)]
pub(super) struct PictureHead {
    pub linear: bool,
}
#[derive(Serialize, Deserialize)]
pub(super) struct MeshHead {
    pub name: String,
    pub corners: u32,
    pub indices: u32,
    pub tangents: bool,
    pub place: [Span; 3],
    pub place_bytes: u8,
    pub uv: [Span; 2],
    pub uv_bytes: u8,
    pub skin_bones: Vec<usize>,
    pub submeshes: Vec<Submesh>,
    pub shapes: Vec<ShapeHead>,
}
#[derive(Serialize, Deserialize)]
pub(super) struct ShapeHead {
    pub name: String,
    pub weight: f32,
    pub offsets: u32,
    /// The furthest any of its offsets goes, of place and of direction.
    pub place: f32,
    pub normal: f32,
}

impl MeshHead {
    /// What its lists come to, unpacked.
    fn raw(&self) -> u64 {
        let corner = CORNER + 3 * usize::from(self.place_bytes) + 2 * usize::from(self.uv_bytes) + if self.tangents { 3 * 2 } else { 0 };
        let offsets: u64 = self.shapes.iter().map(|s| u64::from(s.offsets)).sum();
        u64::from(self.corners) * corner as u64 + u64::from(self.indices) * 3 + offsets * OFFSET as u64 + self.skin_bones.len() as u64 * 64
    }
}

/// A direction on a square: 24 bits, about a twentieth of a degree.
fn square(n: Vec3) -> [u32; 2] {
    let n = if n.is_finite() { n } else { Vec3::ZERO };
    let n = n / n.abs().element_sum().max(1e-12);
    let mut p = n.truncate();
    if n.z < 0.0 {
        p = folded(p);
    }
    [p.x, p.y].map(|x| ((x * 0.5 + 0.5).clamp(0.0, 1.0) * TWELVE).round() as u32)
}
fn folded(p: Vec2) -> Vec2 {
    (Vec2::ONE - vec2(p.y, p.x).abs()) * vec2(1f32.copysign(p.x), 1f32.copysign(p.y))
}
fn unsquare(x: u32, y: u32) -> Vec3 {
    let p = vec2(x as f32, y as f32) / TWELVE * 2.0 - 1.0;
    let z = 1.0 - p.x.abs() - p.y.abs();
    let p = if z < 0.0 { folded(p) } else { p };
    p.extend(z).normalize_or(Vec3::Y)
}

fn cut(name: &str) -> String {
    let mut n = limits::NAME.min(name.len());
    while !name.is_char_boundary(n) {
        n -= 1;
    }
    name[..n].into()
}

/// Two bytes a number are enough while the smallest step is far below what the mesh is made of; a small thing in one mesh with a
/// far-away one takes three.
fn place_bytes(m: &Mesh, place: &[Span; 3]) -> u8 {
    let long = place.iter().fold(0f32, |a, s| a.max(s.long()));
    let edges = m.indices.as_chunks::<3>().0.iter().filter_map(|t| Some(m.positions.get(t[0] as usize)?.distance(*m.positions.get(t[1] as usize)?)));
    let (n, all) = edges.filter(|e| e.is_finite() && *e > 0.0).fold((0u32, 0f64), |(n, a), e| (n + 1, a + f64::from(e)));
    let usual = if n > 0 { all / f64::from(n) } else { f64::INFINITY };
    if f64::from(long) / 65535.0 * 50.0 > usual { 3 } else { 2 }
}

/// Most corners that all shapes together may move, for the shapes of a person's own face to be sent too.
const FACE: usize = 1_500_000;

/// The section, and what it comes to unpacked. The pictures' places in it stay, their bytes do not.
pub fn pack(c: &Character, stop: &(dyn Fn() -> bool + Sync)) -> Result<(Vec<u8>, u32)> {
    c.check()?;
    // A person's own face goes along where it is not most of what is sent: Home has no use for it there.
    let faces = Faces::find(c);
    let mut needed = faces.needed(c);
    if needed.iter().filter_map(|(m, s)| c.meshes.get(*m)?.shapes.get(*s)).map(|s| s.offsets.len()).sum::<usize>() > FACE {
        needed = faces.by_itself().needed(c);
    }
    let s = &c.skeleton;
    let mut lists: Vec<Vec<Vec<(u32, Vec3, Vec3)>>> = vec![];
    let mut meshes = vec![];
    for (k, m) in c.meshes.iter().enumerate() {
        let place = [0, 1, 2].map(|i| Span::of(m.positions.iter().map(|p| p[i])));
        let uv = [0, 1].map(|i| Span::of(m.uvs.iter().map(|p| p[i])));
        let mut kept = vec![];
        let shapes = m.shapes.iter().enumerate().map(|(i, x)| {
            let mut list: Vec<_> =
                if needed.contains(&(k, i)) { x.offsets.iter().filter(|o| o.1.is_finite() && o.2.is_finite()).copied().collect() } else { vec![] };
            list.sort_by_key(|o| o.0);
            let most = |of: fn(&(u32, Vec3, Vec3)) -> Vec3| list.iter().fold(0f32, |a, o| a.max(of(o).abs().max_element()));
            let head = ShapeHead { name: cut(&x.name), weight: x.weight, offsets: list.len() as u32, place: most(|o| o.1), normal: most(|o| o.2) };
            kept.push(list);
            head
        });
        meshes.push(MeshHead {
            name: cut(&m.name),
            corners: u32::try_from(m.positions.len())?,
            indices: u32::try_from(m.indices.len())?,
            tangents: !m.tangents.is_empty(),
            place_bytes: place_bytes(m, &place),
            place,
            // A sixteenth of a point of the largest picture.
            uv_bytes: if uv.iter().any(|s| s.long() > 4.0) { 3 } else { 2 },
            uv,
            skin_bones: m.skin_bones.clone(),
            submeshes: m.submeshes.clone(),
            shapes: shapes.collect(),
        });
        lists.push(kept);
    }
    let head = Head {
        name: cut(&c.name),
        avatar_id: c.avatar_id.clone(),
        bones: (0..s.len())
            .map(|i| Bone { name: cut(&s.names[i]), parent: s.parents[i], pos: s.rest_pos[i], rot: s.rest_rot[i], scale: s.rest_scale[i] })
            .collect(),
        humanoid: c.humanoid.clone(),
        meshes,
        materials: c.materials.iter().map(|m| Material { name: cut(&m.name), ..m.clone() }).collect(),
        pictures: c.pictures.iter().map(|p| PictureHead { linear: p.linear }).collect(),
        phys_bones: c.phys_bones.clone(),
        colliders: c.colliders.clone(),
        view_position: c.view_position,
        eye_look: c.eye_look.clone(),
        eyelids: c.eyelids,
        visemes: c.visemes.clone(),
    };
    limits::check(&head)?;
    let small = postcard::to_stdvec(&head)?;
    ensure!(small.len() <= limits::HEAD_BYTES, "too much of it");
    let mut out = Out::default();
    out.bytes.extend((small.len() as u32).to_le_bytes());
    out.put(&small)?;
    for ((m, h), shapes) in c.meshes.iter().zip(&head.meshes).zip(&lists) {
        ensure!(!stop(), "stopped");
        let (place, uv) = (usize::from(h.place_bytes), usize::from(h.uv_bytes));
        out.put(&m.bind_poses.iter().flat_map(|p| p.to_cols_array()).flat_map(f32::to_le_bytes).collect::<Vec<_>>())?;
        out.put(&planes(&m.positions.iter().flat_map(|p| [0, 1, 2].map(|i| h.place[i].to(p[i], place))).collect::<Vec<_>>(), 3, place, true))?;
        out.put(&planes(&m.normals.iter().flat_map(|n| square(*n)).collect::<Vec<_>>(), 2, 2, true))?;
        if h.tangents {
            let row = |t: &glam::Vec4| {
                let [x, y] = square(t.truncate());
                // Which way the third direction goes, or that this corner has none.
                [x, y, if t.truncate().length_squared() < 1e-12 || !t.is_finite() { 2 } else { u32::from(t.w < 0.0) }]
            };
            out.put(&planes(&m.tangents.iter().flat_map(row).collect::<Vec<_>>(), 3, 2, true))?;
        }
        out.put(&planes(&m.uvs.iter().flat_map(|p| [0, 1].map(|i| h.uv[i].to(p[i], uv))).collect::<Vec<_>>(), 2, uv, true))?;
        out.put(&planes(&m.joints.iter().flatten().map(|j| u32::from(*j)).collect::<Vec<_>>(), 4, 2, true))?;
        out.put(&planes(&m.weights.iter().flat_map(|w| twelfths(*w)).collect::<Vec<_>>(), 4, 2, true))?;
        ensure!(!stop(), "stopped");
        out.put(&planes(&m.indices, 1, 3, true))?;
        let (mut at, mut by) = (vec![], vec![]);
        for (list, h) in shapes.iter().zip(&h.shapes) {
            let mut before = 0;
            for (v, p, n) in list {
                at.push(v - before);
                before = *v;
                let part = |x: f32, most: f32, steps: f32| if most > 0.0 { zig((x / most * steps).round() as i32) } else { 0 };
                by.extend(p.to_array().map(|x| part(x, h.place, 32767.0)));
                by.extend(n.to_array().map(|x| part(x, h.normal, 2047.0)));
            }
        }
        out.put(&planes(&at, 1, 3, false))?;
        out.put(&planes(&by, 6, 2, false))?;
    }
    ensure!(out.bytes.len() <= limits::MODEL_BYTES as usize && out.raw <= limits::MODEL_RAW as usize, "too large");
    Ok((out.bytes, out.raw as u32))
}

/// Weights in 4095ths. The engine divides by their sum, and so does [`unpack`].
fn twelfths(w: [f32; 4]) -> [u32; 4] {
    let w = w.map(|w| if w.is_finite() { w.max(0.0) } else { 0.0 });
    let all: f32 = w.iter().sum();
    if all > 1e-6 { w.map(|w| (w / all * TWELVE).round() as u32) } else { [0; 4] }
}

/// What came from another computer. Every count is looked at before anything is set aside for it, and every index before the avatar is
/// given: the engine may use it as it does one of this computer. Its pictures are still empty.
pub fn unpack(b: &[u8], raw: u32, stop: &(dyn Fn() -> bool + Sync)) -> Result<Character> {
    let until = Instant::now() + UNPACKS_FOR;
    let going = || {
        ensure!(!stop(), "stopped");
        ensure!(Instant::now() < until, "it takes too long");
        Ok(())
    };
    ensure!(b.len() <= limits::MODEL_BYTES as usize && raw <= limits::MODEL_RAW, "too large");
    let mut b = In(b);
    let long = b.number()?;
    ensure!(long <= limits::HEAD_BYTES, "too much of it");
    let head: Head = {
        let small = b.get(long)?;
        let (head, rest) = postcard::take_from_bytes(&small)?;
        ensure!(rest.is_empty(), "more than was asked for");
        head
    };
    limits::check(&head)?;
    let all = head.meshes.iter().map(MeshHead::raw).sum::<u64>() + long as u64;
    ensure!(all == u64::from(raw), "not as large as it says");
    let mut meshes = vec![];
    for h in head.meshes {
        going()?;
        let (n, place, uv) = (h.corners as usize, usize::from(h.place_bytes), usize::from(h.uv_bytes));
        let poses: Vec<f32> = b.get(h.skin_bones.len() * 64)?.as_chunks::<4>().0.iter().map(|x| f32::from_le_bytes(*x)).collect();
        ensure!(poses.iter().all(|x| x.is_finite()), "a bind pose");
        let bind_poses = poses.as_chunks::<16>().0.iter().map(Mat4::from_cols_array).collect();
        let positions = unplanes(&b.get(n * 3 * place)?, 3, place, true)
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| Vec3::from_array([0, 1, 2].map(|i| h.place[i].from(p[i], place))))
            .collect();
        let normals = unplanes(&b.get(n * 4)?, 2, 2, true).as_chunks::<2>().0.iter().map(|[x, y]| unsquare(*x, *y)).collect();
        let tangents = if h.tangents {
            unplanes(&b.get(n * 6)?, 3, 2, true)
                .as_chunks::<3>()
                .0
                .iter()
                .map(|[x, y, w]| if *w > 1 { glam::Vec4::ZERO } else { unsquare(*x, *y).extend(1.0 - 2.0 * *w as f32) })
                .collect()
        } else {
            vec![]
        };
        let uvs =
            unplanes(&b.get(n * 2 * uv)?, 2, uv, true).as_chunks::<2>().0.iter().map(|p| Vec2::from_array([0, 1].map(|i| h.uv[i].from(p[i], uv)))).collect();
        going()?;
        let joints = unplanes(&b.get(n * 8)?, 4, 2, true).as_chunks::<4>().0.iter().map(|j| j.map(|j| j as u16)).collect();
        let weights = unplanes(&b.get(n * 8)?, 4, 2, true)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| {
                let all = w.iter().sum::<u32>().max(1) as f32;
                w.map(|w| w as f32 / all)
            })
            .collect();
        let indices = unplanes(&b.get(h.indices as usize * 3)?, 1, 3, true);
        going()?;
        let offsets = h.shapes.iter().map(|s| s.offsets as usize).sum::<usize>();
        let at = unplanes(&b.get(offsets * 3)?, 1, 3, false);
        let by = unplanes(&b.get(offsets * 12)?, 6, 2, false);
        let mut rows = at.iter().zip(by.as_chunks::<6>().0);
        let shapes = h
            .shapes
            .into_iter()
            .map(|s| {
                let mut v = 0u32;
                let part = |x: u32, most: f32, steps: f32| zag(x) as f32 / steps * most;
                let offsets = rows
                    .by_ref()
                    .take(s.offsets as usize)
                    .map(|(step, [x, y, z, a, b, c])| {
                        // (Out of the mesh is out of the mesh: `check` says so.)
                        v = v.saturating_add(*step);
                        (
                            v,
                            vec3(part(*x, s.place, 32767.0), part(*y, s.place, 32767.0), part(*z, s.place, 32767.0)),
                            vec3(part(*a, s.normal, 2047.0), part(*b, s.normal, 2047.0), part(*c, s.normal, 2047.0)),
                        )
                    })
                    .collect();
                Shape { name: s.name, offsets, weight: s.weight }
            })
            .collect();
        meshes.push(Mesh {
            name: h.name,
            positions,
            normals,
            tangents,
            uvs,
            joints,
            weights,
            skin_bones: h.skin_bones,
            bind_poses,
            indices,
            submeshes: h.submeshes,
            shapes,
        });
    }
    ensure!(b.0.is_empty(), "more than was asked for");
    let (mut names, mut parents, mut pos, mut rot, mut scale) = (vec![], vec![], vec![], vec![], vec![]);
    for b in head.bones {
        names.push(b.name);
        parents.push(b.parent);
        pos.push(b.pos);
        rot.push(b.rot);
        scale.push(b.scale);
    }
    let c = Character {
        name: head.name,
        avatar_id: head.avatar_id,
        // (Its parents come before their children: `limits::check`.)
        skeleton: Skeleton::new(names, parents, pos, rot, scale),
        humanoid: head.humanoid,
        meshes,
        materials: head.materials,
        pictures: head.pictures.iter().map(|p| Picture { linear: p.linear, ..Picture::default() }).collect(),
        phys_bones: head.phys_bones,
        colliders: head.colliders,
        view_position: head.view_position,
        eye_look: head.eye_look,
        eyelids: head.eyelids,
        visemes: head.visemes,
        left_out: vec![],
    };
    ensure!(c.skeleton.world.iter().all(|m| m.is_finite()) && c.skeleton.world_rot.iter().all(|q| q.is_finite()), "bones without a place");
    going()?;
    c.check()?;
    Ok(c)
}
