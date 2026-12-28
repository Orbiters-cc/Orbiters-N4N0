//! A person's own model read into a [`Mesh`]: `.glb`, `.gltf`, `.vrm` (which is a `.glb`), `.fbx` and `.obj`. Only what is seen of
//! something held: triangles as they lie in the file's own pose, one colour picture a material. For a worker: a large file takes a
//! second or two. Whatever is in the file, the answer is a mesh or an [`Unreadable`].
use crate::thing::{Material, Mesh, Picture};
use base64::Engine;
use glam::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4, vec3, vec4};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The endings of what [`read`] reads, for a file dialog.
pub const KINDS: [&str; 5] = ["glb", "gltf", "vrm", "fbx", "obj"];
/// The file, and what it names beside it, together.
pub const LARGEST: u64 = 96 << 20;
pub const MOST_TRIANGLES: usize = 300_000;
const MOST_VERTICES: usize = 3 * MOST_TRIANGLES;
/// More materials than this have their colour only.
const MOST_PICTURES: usize = 16;
/// A picture's longest side; where there are more than [`FEW`], half of it: it is drawn about four hundred pixels high.
const LARGEST_PICTURE: u32 = 1024;
const FEW: usize = 4;

/// Why there is no mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// Not one of [`KINDS`].
    Kind,
    /// The file is not there, or may not be read.
    Gone,
    /// Larger than [`LARGEST`].
    TooLarge,
    /// More than [`MOST_TRIANGLES`], or more than there is memory for.
    TooDetailed,
    /// Packed in a way that is not read here (Draco, meshopt), or a version of the format from long ago.
    Packed,
    /// Nothing in it has a surface.
    Empty,
    Broken,
}
use Unreadable::*;
type Read<T> = Result<T, Unreadable>;

/// Reads the model and the pictures it names, which have to be beside it or in a folder beside it.
pub fn read(path: &Path) -> Read<Arc<Mesh>> {
    let kind = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    if !KINDS.contains(&&*kind) {
        return Err(Kind);
    }
    let mut beside = Beside { folder: path.parent().map(Path::to_path_buf), left: LARGEST };
    let data = beside.load(path)?;
    match &*kind {
        "fbx" => ufbx_file(&data, false, &path.file_stem().unwrap_or_default().to_string_lossy(), &mut beside),
        "obj" => ufbx_file(&data, true, &path.file_stem().unwrap_or_default().to_string_lossy(), &mut beside),
        _ => gltf(&data, &mut beside),
    }
}

/// The folder of the model, and how much may still be read there.
struct Beside {
    folder: Option<PathBuf>,
    left: u64,
}
impl Beside {
    fn load(&mut self, path: &Path) -> Read<Vec<u8>> {
        let about = std::fs::metadata(path).map_err(|_| Gone)?;
        if !about.is_file() {
            return Err(Gone);
        }
        self.left = self.left.checked_sub(about.len()).ok_or(TooLarge)?;
        std::fs::read(path).map_err(|_| Gone)
    }
    /// A file the model names. Never one outside its folder, whatever the name says.
    fn named(&mut self, name: &str) -> Read<Vec<u8>> {
        let inside = |p: &Path| p.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
        let name = Path::new(name);
        let folder = self.folder.clone().ok_or(Gone)?;
        if name.as_os_str().is_empty() || !inside(name) || name.to_string_lossy().contains(':') {
            return Err(Gone);
        }
        self.load(&folder.join(name))
    }
}

/// What is gathered on the way, in the stage's own space: x turned round, for the files are right-handed and the stage is not.
#[derive(Default)]
struct Building {
    mesh: Mesh,
    /// The triangles of each material.
    of: Vec<Vec<u32>>,
}
/// Triangles that share a material, before they are moved to where they belong.
#[derive(Default)]
struct Piece {
    positions: Vec<Vec3>,
    /// These three as long as `positions`, or empty.
    normals: Vec<Vec3>,
    uvs: Vec<Vec2>,
    colors: Vec<Vec4>,
    indices: Vec<u32>,
}
impl Building {
    fn new(materials: Vec<Material>) -> Self {
        Self { of: vec![vec![]; materials.len()], mesh: Mesh { materials, ..Mesh::default() } }
    }
    fn add(&mut self, p: Piece, material: usize, at: Mat4) -> Read<()> {
        let from = self.mesh.positions.len();
        let n = p.positions.len();
        let triangles: usize = self.of.iter().map(|i| i.len() / 3).sum::<usize>() + p.indices.len() / 3;
        if from + n > MOST_VERTICES || triangles > MOST_TRIANGLES {
            return Err(TooDetailed);
        }
        let round = vec3(-1.0, 1.0, 1.0);
        let normals = if p.normals.len() == n { p.normals } else { flat_or_smooth(&p.positions, &p.indices) };
        let turn = Mat3::from_mat4(at);
        let turn = if turn.determinant().abs() > 1e-20 { turn.inverse().transpose() } else { Mat3::IDENTITY };
        self.mesh.positions.extend(p.positions.iter().map(|v| at.transform_point3(*v) * round));
        self.mesh.normals.extend(normals.iter().map(|v| (turn * v.normalize_or(Vec3::Y)).normalize_or(Vec3::Y) * round));
        let or = |full: bool| if full { n } else { 0 };
        self.mesh.uvs.extend(p.uvs.iter().take(or(p.uvs.len() == n)));
        self.mesh.uvs.resize(from + n, Vec2::ZERO);
        self.mesh.colors.extend(p.colors.iter().take(or(p.colors.len() == n)));
        self.mesh.colors.resize(from + n, Vec4::ONE);
        let of = self.of.get_mut(material).ok_or(Broken)?;
        of.extend(p.indices.chunks_exact(3).filter(|t| t.iter().all(|i| (*i as usize) < n)).flatten().map(|i| i + from as u32));
        Ok(())
    }
    fn done(mut self) -> Read<Arc<Mesh>> {
        for (m, of) in self.of.into_iter().enumerate().filter(|(_, i)| !i.is_empty()) {
            let from = self.mesh.indices.len() as u32;
            self.mesh.indices.extend(of);
            self.mesh.parts.push((from..self.mesh.indices.len() as u32, m));
        }
        if self.mesh.indices.is_empty() {
            return Err(Empty);
        }
        if self.mesh.colors.iter().all(|c| *c == Vec4::ONE) {
            self.mesh.colors.clear();
        }
        let mesh = self.mesh.new();
        let [a, b] = mesh.bounds();
        let size = b - a;
        // A single point has no size to fit, and neither has what goes on without end.
        if size.is_finite() && size.max_element() > 1e-9 && size.max_element() < 1e12 { Ok(mesh) } else { Err(Empty) }
    }
}
fn flat_or_smooth(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut out = vec![Vec3::ZERO; positions.len()];
    for t in indices.chunks_exact(3) {
        if let [Some(a), Some(b), Some(c)] = [t[0], t[1], t[2]].map(|i| positions.get(i as usize)) {
            let n = (*b - *a).cross(*c - *a);
            for i in t {
                out[*i as usize] += n;
            }
        }
    }
    out
}

/// A picture as it is drawn. `solid`: its alpha means nothing.
fn picture(data: &[u8], solid: bool, largest: u32) -> Option<Arc<Picture>> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(16384), Some(16384), Some(512 << 20));
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let img = if img.width().max(img.height()) > largest { img.thumbnail(largest, largest) } else { img };
    let mut img = img.into_rgba8();
    if solid {
        img.pixels_mut().for_each(|p| p.0[3] = 255);
    }
    Picture::new(img.width(), img.height(), img.into_raw())
}

// ---------------------------------------------------------------------------------------------------------------- glTF

struct Gltf<'a> {
    json: Value,
    buffers: Vec<std::borrow::Cow<'a, [u8]>>,
}
const NOTHING: Value = Value::Null;
fn list<'v>(v: &'v Value, name: &str) -> &'v [Value] {
    v.get(name).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}
fn number(v: &Value, name: &str) -> Option<usize> {
    v.get(name).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok())
}
fn floats<const N: usize>(v: &Value, name: &str) -> Option<[f32; N]> {
    let a = v.get(name)?.as_array()?;
    let mut out = [0.0; N];
    for (o, x) in out.iter_mut().zip(a) {
        *o = x.as_f64()? as f32;
    }
    (a.len() == N && out.iter().all(|x| x.is_finite())).then_some(out)
}

impl Gltf<'_> {
    fn bytes(&self, view: usize) -> Read<(&[u8], usize)> {
        let v = list(&self.json, "bufferViews").get(view).ok_or(Broken)?;
        let buffer = self.buffers.get(number(v, "buffer").ok_or(Broken)?).ok_or(Broken)?;
        let from = number(v, "byteOffset").unwrap_or(0);
        let end = from.checked_add(number(v, "byteLength").ok_or(Broken)?).ok_or(Broken)?;
        Ok((buffer.get(from..end).ok_or(Broken)?, number(v, "byteStride").unwrap_or(0)))
    }

    /// All numbers of an accessor, and how many go together.
    fn numbers(&self, accessor: usize) -> Read<(Vec<f32>, usize)> {
        let a = list(&self.json, "accessors").get(accessor).ok_or(Broken)?;
        let n = match a.get("type").and_then(Value::as_str) {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            Some("MAT4") => 16,
            _ => return Err(Broken),
        };
        let count = number(a, "count").ok_or(Broken)?;
        if count > MOST_VERTICES {
            return Err(TooDetailed);
        }
        let kind = number(a, "componentType").ok_or(Broken)?;
        let size = match kind {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return Err(Broken),
        };
        // Without a view it is all zeros.
        let Some(view) = number(a, "bufferView") else { return Ok((vec![0.0; count * n], n)) };
        let (data, stride) = self.bytes(view)?;
        let stride = if stride == 0 { size * n } else { stride };
        let whole = a.get("normalized").and_then(Value::as_bool).unwrap_or(false);
        let mut out = Vec::with_capacity(count * n);
        let from = number(a, "byteOffset").unwrap_or(0);
        for i in 0..count {
            let at = i.checked_mul(stride).and_then(|x| x.checked_add(from)).ok_or(Broken)?;
            let one = data.get(at..at.checked_add(size * n).ok_or(Broken)?).ok_or(Broken)?;
            out.extend(one.chunks_exact(size).map(|b| {
                let (x, most) = match kind {
                    5120 => (b[0] as i8 as f32, 127.0),
                    5121 => (b[0] as f32, 255.0),
                    5122 => (i16::from_le_bytes([b[0], b[1]]) as f32, 32767.0),
                    5123 => (u16::from_le_bytes([b[0], b[1]]) as f32, 65535.0),
                    5125 => (u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32, 1.0),
                    _ => (f32::from_le_bytes([b[0], b[1], b[2], b[3]]), 1.0),
                };
                if whole { (x / most).max(-1.0) } else { x }
            }));
        }
        Ok((out, n))
    }
    fn attribute<const N: usize>(&self, from: &Value, name: &str) -> Read<Vec<[f32; N]>> {
        let Some(a) = number(from, name) else { return Ok(vec![]) };
        let (v, n) = self.numbers(a)?;
        // A colour may be without its alpha.
        Ok(v.chunks_exact(n).map(|c| std::array::from_fn(|i| c.get(i).copied().unwrap_or(1.0))).collect())
    }

    /// Where each node is, and which are in the scene.
    fn nodes(&self) -> (Vec<Mat4>, Vec<usize>) {
        let nodes = list(&self.json, "nodes");
        let own: Vec<Mat4> = nodes
            .iter()
            .map(|n| match floats::<16>(n, "matrix") {
                Some(m) => Mat4::from_cols_array(&m),
                None => {
                    let turn = floats::<4>(n, "rotation").map_or(Quat::IDENTITY, |q| Quat::from_array(q));
                    let turn = if turn.length_squared() > 1e-12 { turn.normalize() } else { Quat::IDENTITY };
                    let size = floats::<3>(n, "scale").map_or(Vec3::ONE, Vec3::from);
                    Mat4::from_scale_rotation_translation(size, turn, floats::<3>(n, "translation").map_or(Vec3::ZERO, Vec3::from))
                }
            })
            .collect();
        let below = |n: usize| list(&nodes[n], "children").iter().filter_map(|c| c.as_u64().map(|c| c as usize)).filter(|c| *c < nodes.len());
        let mut child = vec![false; nodes.len()];
        (0..nodes.len()).flat_map(below).for_each(|c| child[c] = true);
        let mut at = own.clone();
        // Each once, whatever a broken file says about who is below whom.
        let walk = |tops: Vec<usize>, at: &mut Vec<Mat4>| {
            let mut seen = vec![false; nodes.len()];
            let mut order = vec![];
            let mut next: Vec<(usize, Mat4)> = tops.into_iter().filter(|n| *n < nodes.len()).map(|n| (n, Mat4::IDENTITY)).collect();
            while let Some((n, above)) = next.pop() {
                if std::mem::replace(&mut seen[n], true) {
                    continue;
                }
                at[n] = above * own[n];
                order.push(n);
                next.extend(below(n).map(|c| (c, at[n])));
            }
            order
        };
        let tops: Vec<usize> = (0..nodes.len()).filter(|n| !child[*n]).collect();
        let all = walk(tops, &mut at);
        let scene = list(&self.json, "scenes").get(number(&self.json, "scene").unwrap_or(0));
        let shown = scene.map(|s| list(s, "nodes").iter().filter_map(|n| n.as_u64().map(|n| n as usize)).collect::<Vec<_>>()).filter(|s| !s.is_empty());
        let drawn = match shown {
            Some(s) => walk(s, &mut at.clone()),
            None => all,
        };
        (at, drawn)
    }

    /// Where the joints of a skin take a vertex.
    fn skin(&self, skin: usize, at: &[Mat4]) -> Read<Vec<Mat4>> {
        let s = list(&self.json, "skins").get(skin).ok_or(Broken)?;
        let back = match number(s, "inverseBindMatrices") {
            Some(a) => self.numbers(a)?,
            None => (vec![], 16),
        };
        if back.1 != 16 {
            return Err(Broken);
        }
        list(s, "joints")
            .iter()
            .enumerate()
            .map(|(i, j)| {
                let joint = j.as_u64().and_then(|j| at.get(j as usize)).ok_or(Broken)?;
                let back = back.0.get(i * 16..i * 16 + 16).map_or(Mat4::IDENTITY, Mat4::from_cols_slice);
                Ok(*joint * back)
            })
            .collect()
    }

    fn piece(&self, p: &Value, uv: usize, moved: Option<&UvMove>, skin: Option<&[Mat4]>) -> Read<Piece> {
        let a = p.get("attributes").unwrap_or(&NOTHING);
        let mut positions: Vec<Vec3> = self.attribute::<3>(a, "POSITION")?.into_iter().map(Vec3::from).collect();
        let n = positions.len();
        let mut normals: Vec<Vec3> = self.attribute::<3>(a, "NORMAL")?.into_iter().map(Vec3::from).collect();
        let mut uvs: Vec<Vec2> = self.attribute::<2>(a, &format!("TEXCOORD_{uv}"))?.into_iter().map(Vec2::from).collect();
        if let Some(m) = moved {
            uvs.iter_mut().for_each(|p| *p = m.of(*p));
        }
        let colors = self.attribute::<4>(a, "COLOR_0")?.into_iter().map(Vec4::from).collect();
        if let Some(skin) = skin {
            let (joints, weights) = (self.attribute::<4>(a, "JOINTS_0")?, self.attribute::<4>(a, "WEIGHTS_0")?);
            if joints.len() == n && weights.len() == n {
                for i in 0..n {
                    let all: f32 = weights[i].iter().sum();
                    if !(all > 1e-6) {
                        continue;
                    }
                    let mut m = Mat4::ZERO;
                    for k in 0..4 {
                        m += skin.get(joints[i][k] as usize).copied().unwrap_or(Mat4::IDENTITY) * (weights[i][k] / all);
                    }
                    positions[i] = m.transform_point3(positions[i]);
                    if let Some(v) = normals.get_mut(i) {
                        *v = m.transform_vector3(*v);
                    }
                }
            }
        }
        let order: Vec<u32> = match number(p, "indices") {
            Some(i) => {
                // Not through floats: those are exact only to sixteen million, and more vertices than that there are not.
                self.numbers(i)?.0.into_iter().map(|x| x as u32).collect()
            }
            None => (0..n as u32).collect(),
        };
        let indices = match number(p, "mode").unwrap_or(4) {
            4 => order,
            5 => order.windows(3).enumerate().flat_map(|(i, w)| if i % 2 == 0 { [w[0], w[1], w[2]] } else { [w[1], w[0], w[2]] }).collect(),
            6 => order.get(1..).unwrap_or_default().windows(2).flat_map(|w| [order[0], w[0], w[1]]).collect(),
            // Points and lines.
            _ => vec![],
        };
        Ok(Piece { positions, normals, uvs, colors, indices })
    }
}

/// `KHR_texture_transform`.
struct UvMove {
    offset: Vec2,
    turn: f32,
    size: Vec2,
}
impl UvMove {
    fn of(&self, p: Vec2) -> Vec2 {
        let (s, c) = self.turn.sin_cos();
        let p = p * self.size;
        self.offset + Vec2::new(c * p.x + s * p.y, c * p.y - s * p.x)
    }
}

fn gltf(data: &[u8], beside: &mut Beside) -> Read<Arc<Mesh>> {
    let (json, inside) = if data.starts_with(b"glTF") { glb(data)? } else { (data, None) };
    let json: Value = serde_json::from_slice(json.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(json)).map_err(|_| Broken)?;
    if !json.get("asset").is_some_and(Value::is_object) {
        return Err(Broken);
    }
    if json["asset"]["version"].as_str().is_some_and(|v| v.starts_with("1.")) {
        return Err(Packed);
    }
    let packed = ["KHR_draco_mesh_compression", "EXT_meshopt_compression", "KHR_meshopt_compression"];
    if list(&json, "extensionsRequired").iter().any(|e| e.as_str().is_some_and(|e| packed.contains(&e))) {
        return Err(Packed);
    }
    let mut buffers = vec![];
    for (i, b) in list(&json, "buffers").iter().enumerate() {
        buffers.push(match b.get("uri").and_then(Value::as_str) {
            Some(uri) => linked(uri, beside)?.into(),
            None if i == 0 => inside.ok_or(Broken)?.into(),
            None => return Err(Broken),
        });
    }
    let g = Gltf { json, buffers };

    // The materials, and one more for what has none.
    let mut pictures: HashMap<(usize, bool), Option<Arc<Picture>>> = HashMap::new();
    let materials = list(&g.json, "materials");
    let image_of = |m: &Value| {
        let t = number(m.get("pbrMetallicRoughness")?.get("baseColorTexture")?, "index")?;
        number(list(&g.json, "textures").get(t)?, "source")
    };
    let mut used: Vec<usize> = materials.iter().filter_map(image_of).collect();
    used.sort_unstable();
    used.dedup();
    let largest = if used.len() > FEW { LARGEST_PICTURE / 2 } else { LARGEST_PICTURE };
    let mut stuffs = vec![];
    let mut uvs = vec![];
    for m in materials {
        let pbr = m.get("pbrMetallicRoughness").unwrap_or(&NOTHING);
        let (solid, cut) = match m.get("alphaMode").and_then(Value::as_str) {
            Some("MASK") => (false, m.get("alphaCutoff").and_then(Value::as_f64).unwrap_or(0.5) as f32),
            Some("BLEND") => (false, 0.5),
            _ => (true, 0.0),
        };
        let image = image_of(m);
        let picture = image.and_then(|i| {
            if pictures.len() >= MOST_PICTURES && !pictures.contains_key(&(i, solid)) {
                return None;
            }
            pictures.entry((i, solid)).or_insert_with(|| picture(&image_data(&g, i, beside).ok()?, solid, largest)).clone()
        });
        let color = floats::<4>(pbr, "baseColorFactor").map_or(Vec4::ONE, Vec4::from).clamp(Vec4::ZERO, Vec4::ONE);
        // A colour that lets all through would be nothing at all.
        let color = if solid || color.w <= cut { color.truncate().extend(1.0) } else { color };
        let told = |name: &str, other: f32| pbr.get(name).and_then(Value::as_f64).map_or(other, |x| (x as f32).clamp(0.0, 1.0));
        // The format says metal where nothing is said, which most files without it do not mean; a picture of it is not read.
        let metal = if pbr.get("metallicRoughnessTexture").is_some() { 0.0 } else { told("metallicFactor", 0.0) };
        let glow = if m.get("emissiveTexture").is_some() {
            Vec3::ZERO
        } else {
            floats::<3>(m, "emissiveFactor").map_or(Vec3::ZERO, Vec3::from).clamp(Vec3::ZERO, Vec3::ONE)
        };
        stuffs.push(Material { color, picture, metal, rough: told("roughnessFactor", 0.8).max(0.3), glow: glow * 0.4, cut, plush: 0.0 });
        let t = pbr.get("baseColorTexture").unwrap_or(&NOTHING);
        let x = t.get("extensions").and_then(|e| e.get("KHR_texture_transform"));
        let moved = x.map(|x| UvMove {
            offset: floats::<2>(x, "offset").map_or(Vec2::ZERO, Vec2::from),
            turn: x.get("rotation").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            size: floats::<2>(x, "scale").map_or(Vec2::ONE, Vec2::from),
        });
        uvs.push((x.and_then(|x| number(x, "texCoord")).or(number(t, "texCoord")).unwrap_or(0), moved));
    }
    stuffs.push(Material::default());
    uvs.push((0, None));

    let (at, drawn) = g.nodes();
    // The first version of VRM looks the other way.
    let round = if g.json.get("extensions").is_some_and(|e| e.get("VRM").is_some()) { Mat4::from_rotation_y(std::f32::consts::PI) } else { Mat4::IDENTITY };
    let last = stuffs.len() - 1;
    let mut b = Building::new(stuffs);
    for n in drawn {
        let node = &list(&g.json, "nodes")[n];
        let Some(mesh) = number(node, "mesh") else { continue };
        let mesh = list(&g.json, "meshes").get(mesh).ok_or(Broken)?;
        let skin = number(node, "skin").map(|s| g.skin(s, &at)).transpose()?;
        for p in list(mesh, "primitives") {
            if packed.iter().any(|e| p.get("extensions").is_some_and(|x| x.get(*e).is_some()))
                && number(p.get("attributes").unwrap_or(&NOTHING), "POSITION").is_none()
            {
                return Err(Packed);
            }
            let m = number(p, "material").filter(|m| *m < last).unwrap_or(last);
            let piece = g.piece(p, uvs[m].0, uvs[m].1.as_ref(), skin.as_deref())?;
            // What has a skin is where its joints are, wherever its own node is.
            b.add(piece, m, round * if skin.is_some() { Mat4::IDENTITY } else { at[n] })?;
        }
    }
    b.done()
}

/// The two parts of a `.glb`.
fn glb(data: &[u8]) -> Read<(&[u8], Option<&[u8]>)> {
    let word = |at: usize| data.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).ok_or(Broken);
    if word(4)? != 2 {
        return Err(Packed);
    }
    let (mut at, mut json, mut inside) = (12, None, None);
    while at + 8 <= data.len() {
        let long = word(at)?;
        let chunk = data.get(at + 8..(at + 8).checked_add(long).ok_or(Broken)?).ok_or(Broken)?;
        match word(at + 4)? {
            0x4E4F_534A => json = json.or(Some(chunk)),
            0x004E_4942 => inside = inside.or(Some(chunk)),
            _ => {}
        }
        at += 8 + long.next_multiple_of(4);
    }
    Ok((json.ok_or(Broken)?, inside))
}

/// What a `uri` holds or names.
fn linked(uri: &str, beside: &mut Beside) -> Read<Vec<u8>> {
    match uri.strip_prefix("data:") {
        Some(d) => {
            let (_, text) = d.split_once("base64,").ok_or(Broken)?;
            base64::engine::general_purpose::STANDARD.decode(text.trim_end()).map_err(|_| Broken)
        }
        None => beside.named(&plain(uri).ok_or(Broken)?),
    }
}
/// `%20` and the like undone.
fn plain(uri: &str) -> Option<String> {
    let mut out = vec![];
    let mut b = uri.bytes();
    while let Some(c) = b.next() {
        out.push(if c == b'%' {
            let digit = |c: Option<u8>| (c? as char).to_digit(16);
            (digit(b.next())? * 16 + digit(b.next())?) as u8
        } else {
            c
        });
    }
    String::from_utf8(out).ok()
}
fn image_data<'g>(g: &'g Gltf, image: usize, beside: &mut Beside) -> Read<std::borrow::Cow<'g, [u8]>> {
    let i = list(&g.json, "images").get(image).ok_or(Broken)?;
    match (i.get("uri").and_then(Value::as_str), number(i, "bufferView")) {
        (Some(uri), _) => Ok(linked(uri, beside)?.into()),
        (None, Some(v)) => Ok(g.bytes(v)?.0.into()),
        _ => Err(Broken),
    }
}

// ------------------------------------------------------------------------------------------------------ .fbx and .obj

fn ufbx_file(data: &[u8], obj: bool, stem: &str, beside: &mut Beside) -> Read<Arc<Mesh>> {
    let mtl = if obj { materials_beside(data, stem, beside) } else { None };
    // A broken file must not keep a worker for ever.
    let until = Instant::now() + Duration::from_secs(30);
    let go_on = move |_: &ufbx::Progress| if Instant::now() > until { ufbx::ProgressResult::Cancel } else { ufbx::ProgressResult::Continue };
    let memory = || ufbx::AllocatorOpts { memory_limit: 768 << 20, ..Default::default() };
    let opts = ufbx::LoadOpts {
        ignore_animation: true,
        evaluate_skinning: true,
        load_external_files: false,
        generate_missing_normals: true,
        file_format: if obj { ufbx::FileFormat::Obj } else { ufbx::FileFormat::Fbx },
        obj_mtl_data: mtl.as_deref().map_or(ufbx::BlobOpt::Unset, ufbx::BlobOpt::Ref),
        target_axes: ufbx::CoordinateAxes {
            right: ufbx::CoordinateAxis::PositiveX,
            up: ufbx::CoordinateAxis::PositiveY,
            front: ufbx::CoordinateAxis::PositiveZ,
        },
        temp_allocator: memory(),
        result_allocator: memory(),
        progress_cb: ufbx::ProgressCb::Ref(&go_on),
        progress_interval_hint: 1 << 20,
        ..Default::default()
    };
    let scene = ufbx::load_memory(data, opts).map_err(|e| match e.type_ {
        ufbx::ErrorType::OutOfMemory | ufbx::ErrorType::MemoryLimit | ufbx::ErrorType::AllocationLimit | ufbx::ErrorType::Cancelled => TooDetailed,
        ufbx::ErrorType::UnsupportedVersion => Packed,
        ufbx::ErrorType::EmptyFile => Empty,
        _ => Broken,
    })?;
    // What programs put beside a model for collisions is not to be seen.
    let shown: Vec<(&ufbx::Node, &ufbx::Mesh)> = scene
        .nodes
        .iter()
        .filter(|n| n.visible && !n.element.name.starts_with("UCX_"))
        .filter_map(|n| n.mesh.as_ref().map(|m| (&**n, &**m)))
        .filter(|(_, m)| m.num_triangles > 0)
        .collect();
    if shown.iter().map(|(_, m)| m.num_triangles).sum::<usize>() > MOST_TRIANGLES {
        return Err(TooDetailed);
    }

    let map =
        |m: &ufbx::Material| if m.pbr.base_color.texture.is_some() { m.pbr.base_color.texture.as_deref().map(|t| t as *const ufbx::Texture) } else { None };
    let mut with: Vec<_> = scene.materials.iter().filter_map(|m| map(m)).collect();
    with.sort_unstable();
    with.dedup();
    let largest = if with.len() > FEW { LARGEST_PICTURE / 2 } else { LARGEST_PICTURE };
    let mut pictures: HashMap<(u32, bool), Option<Arc<Picture>>> = HashMap::new();
    let mut stuffs = vec![];
    let mut place: HashMap<u32, usize> = HashMap::new();
    for m in scene.materials.iter() {
        let cut = if m.pbr.opacity.texture.is_some() { 0.5 } else { 0.0 };
        let picture = m.pbr.base_color.texture.as_ref().and_then(|t| {
            let key = (t.element.element_id, cut == 0.0);
            if pictures.len() >= MOST_PICTURES && !pictures.contains_key(&key) {
                return None;
            }
            pictures.entry(key).or_insert_with(|| picture(&texture_data(t, stem, beside)?, cut == 0.0, largest)).clone()
        });
        let c = &m.pbr.base_color;
        let k = if m.pbr.base_factor.has_value { m.pbr.base_factor.value_vec4.x as f32 } else { 1.0 };
        let c = if c.has_value { vec3(c.value_vec4.x as f32, c.value_vec4.y as f32, c.value_vec4.z as f32) * k } else { Vec3::ONE };
        // Many files say black, or anything, where a picture is.
        let c = if picture.is_some() || !c.is_finite() { Vec3::ONE } else { c.clamp(Vec3::ZERO, Vec3::ONE) };
        place.insert(m.element.element_id, stuffs.len());
        stuffs.push(Material { color: c.extend(1.0), picture, cut, ..Material::default() });
    }
    stuffs.push(Material::default());
    let last = stuffs.len() - 1;

    let mut b = Building::new(stuffs);
    for (node, mesh) in shown {
        let v3 = |v: ufbx::Vec3| vec3(v.x as f32, v.y as f32, v.z as f32);
        let m = &node.geometry_to_world;
        let to_world = Mat4::from_cols(
            vec4(m.m00 as f32, m.m10 as f32, m.m20 as f32, 0.0),
            vec4(m.m01 as f32, m.m11 as f32, m.m21 as f32, 0.0),
            vec4(m.m02 as f32, m.m12 as f32, m.m22 as f32, 0.0),
            vec4(m.m03 as f32, m.m13 as f32, m.m23 as f32, 1.0),
        );
        let at = if mesh.skinned_is_local { to_world } else { Mat4::IDENTITY };
        let (points, normals) = (&mesh.skinned_position, &mesh.skinned_normal);
        let mut pieces: HashMap<usize, (Piece, HashMap<[u32; 5], u32>)> = HashMap::new();
        let mut tri = vec![0u32; mesh.max_face_triangles.max(1) * 3];
        for (f, face) in mesh.faces.iter().enumerate().filter(|(_, f)| f.num_indices >= 3) {
            let slot = mesh.face_material.get(f).copied().unwrap_or(0) as usize;
            let of = node.materials.get(slot).or_else(|| mesh.materials.get(slot)).and_then(|m| place.get(&m.element.element_id)).copied().unwrap_or(last);
            let (piece, known) = pieces.entry(of).or_default();
            let n = mesh.triangulate_face(&mut tri, *face) as usize;
            for corner in tri.iter().take(n * 3) {
                let i = *corner as usize;
                let p = points.values.get(points.indices.get(i).copied().unwrap_or(0) as usize).copied().ok_or(Broken)?;
                let nrm = if normals.exists { v3(normals[i]) } else { Vec3::Y };
                let uv = if mesh.vertex_uv.exists { Vec2::new(mesh.vertex_uv[i].x as f32, 1.0 - mesh.vertex_uv[i].y as f32) } else { Vec2::ZERO };
                let point = points.indices.get(i).copied().unwrap_or(0);
                let color = mesh.vertex_color.exists.then(|| mesh.vertex_color[i]);
                let tint = color.map_or(Vec4::ONE, |c| vec4(c.x as f32, c.y as f32, c.z as f32, 1.0).clamp(Vec4::ZERO, Vec4::ONE));
                let hue = (tint.x * 255.0) as u32 | ((tint.y * 255.0) as u32) << 8 | ((tint.z * 255.0) as u32) << 16;
                // One vertex for the corners that are the same.
                let side = (nrm * 400.0).as_ivec3();
                let side = (side.x as u32).wrapping_mul(0x9E37_79B1) ^ (side.y as u32).wrapping_mul(0x85EB_CA77) ^ (side.z as u32).wrapping_mul(0xC2B2_AE3D);
                let index = *known.entry([point, side, uv.x.to_bits(), uv.y.to_bits(), hue]).or_insert_with(|| {
                    piece.positions.push(v3(p));
                    piece.normals.push(nrm);
                    piece.uvs.push(uv);
                    piece.colors.push(tint);
                    piece.positions.len() as u32 - 1
                });
                piece.indices.push(index);
            }
        }
        let mut pieces: Vec<_> = pieces.into_iter().collect();
        pieces.sort_unstable_by_key(|p| p.0);
        for (of, (piece, _)) in pieces {
            b.add(piece, of, at)?;
        }
    }
    b.done()
}

/// The `.mtl` an `.obj` names, or the one called as it is.
fn materials_beside(obj: &[u8], stem: &str, beside: &mut Beside) -> Option<Vec<u8>> {
    let named =
        obj.split(|c| *c == b'\n').take(2000).find_map(|l| l.trim_ascii().strip_prefix(b"mtllib ")).map(|n| String::from_utf8_lossy(n).trim().to_string());
    named.and_then(|n| beside.named(last_name(&n)).ok()).or_else(|| beside.named(&format!("{stem}.mtl")).ok())
}
fn last_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}
/// A picture from inside the file, or from where such pictures are kept beside it. The paths in these files are of the computer they
/// were made on: only their last name counts.
fn texture_data(t: &ufbx::Texture, stem: &str, beside: &mut Beside) -> Option<Vec<u8>> {
    if !t.content.is_empty() {
        return Some(t.content.to_vec());
    }
    let name = [&t.relative_filename, &t.filename].iter().map(|n| last_name(n).to_string()).find(|n| !n.is_empty())?;
    [name.clone(), format!("{stem}.fbm/{name}"), format!("textures/{name}"), format!("Textures/{name}")].iter().find_map(|n| beside.named(n).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn alone() -> Beside {
        Beside { folder: None, left: LARGEST }
    }
    fn folder(name: &str) -> PathBuf {
        let at = std::env::temp_dir().join(format!("orbiters-character-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&at).unwrap();
        at
    }

    fn png() -> Vec<u8> {
        let mut data = vec![];
        let pixels = [255, 0, 0, 0, 0, 255, 0, 255].repeat(2);
        image::ImageEncoder::write_image(image::codecs::png::PngEncoder::new(&mut data), &pixels, 2, 2, image::ExtendedColorType::Rgba8).unwrap();
        data
    }
    /// Two triangles one before the other, the first with a picture, as a `.glb`. `change` may spoil what it says.
    fn small(change: impl Fn(&mut Value)) -> Vec<u8> {
        let mut bin: Vec<u8> = vec![];
        for p in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 2.0, 0.0]] {
            p.iter().for_each(|x| bin.extend(x.to_le_bytes()));
        }
        [0u16, 1, 2, 0].iter().for_each(|i| bin.extend(i.to_le_bytes()));
        for p in [[0.0f32, 0.0], [1.0, 0.0], [0.0, 1.0]] {
            p.iter().for_each(|x| bin.extend(x.to_le_bytes()));
        }
        let at = bin.len();
        let image = png();
        bin.extend(&image);
        bin.resize(bin.len().next_multiple_of(4), 0);
        let ones = bin.len();
        bin.extend([255; 12]);
        let mut j = json!({
            "asset": { "version": "2.0" },
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "children": [1], "translation": [0.0, 1.0, 0.0] }, { "mesh": 0, "translation": [3.0, 0.0, 1.0] }],
            "meshes": [{ "primitives": [
                { "attributes": { "POSITION": 0, "TEXCOORD_0": 2 }, "indices": 1, "material": 0 },
                { "attributes": { "POSITION": 0 }, "mode": 5 }
            ] }],
            "materials": [{ "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 }, "baseColorFactor": [0.5, 1.0, 1.0, 1.0] } }],
            "textures": [{ "source": 0 }],
            "images": [{ "bufferView": 3, "mimeType": "image/png" }],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
                { "bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR" },
                { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" }
            ],
            "bufferViews": [
                { "buffer": 0, "byteLength": 36 },
                { "buffer": 0, "byteOffset": 36, "byteLength": 6 },
                { "buffer": 0, "byteOffset": 44, "byteLength": 24 },
                { "buffer": 0, "byteOffset": at, "byteLength": image.len() },
                { "buffer": 0, "byteOffset": ones, "byteLength": 12 }
            ],
            "buffers": [{ "byteLength": bin.len() }]
        });
        change(&mut j);
        pack(&j, &bin)
    }
    fn pack(j: &Value, bin: &[u8]) -> Vec<u8> {
        let mut text = serde_json::to_vec(j).unwrap();
        text.resize(text.len().next_multiple_of(4), b' ');
        let mut out = b"glTF".to_vec();
        for n in [2, 28 + text.len() + bin.len(), text.len(), 0x4E4F_534A] {
            out.extend((n as u32).to_le_bytes());
        }
        out.extend(&text);
        out.extend((bin.len() as u32).to_le_bytes());
        out.extend(0x004E_4942u32.to_le_bytes());
        out.extend(bin);
        out
    }

    #[test]
    fn a_glb_is_read_where_its_nodes_put_it() {
        let m = gltf(&small(|_| {}), &mut alone()).unwrap();
        assert_eq!((m.indices.len(), m.parts.len()), (6, 2));
        // The other way round in x: the stage is left-handed.
        assert_eq!(m.bounds(), [vec3(-4.0, 1.0, 1.0), vec3(-3.0, 3.0, 1.0)]);
        let stuff = &m.materials[m.parts[0].1];
        assert_eq!(stuff.color, vec4(0.5, 1.0, 1.0, 1.0));
        // Nothing is said about its alpha: it is not looked at.
        assert_eq!(stuff.picture.as_ref().unwrap().levels[0].0[3], 255);
        assert!(m.materials[m.parts[1].1].picture.is_none());
        assert!(m.normals.iter().all(|n| n.z.abs() > 0.99));
    }

    #[test]
    fn a_skin_takes_it_to_its_joints() {
        let skinned = |weights: u32| {
            small(|j| {
                j["nodes"] = json!([{ "children": [1, 2] }, { "mesh": 0, "skin": 0, "translation": [50.0, 0.0, 0.0] }, { "translation": [0.0, 0.0, 7.0] }]);
                j["skins"] = json!([{ "joints": [2] }]);
                let more = j["accessors"].as_array_mut().unwrap();
                more.push(json!({ "componentType": 5121, "count": 3, "type": "VEC4" }));
                more.push(json!({ "bufferView": 4, "componentType": 5121, "normalized": true, "count": weights, "type": "VEC4" }));
                j["meshes"][0]["primitives"] = json!([{ "attributes": { "POSITION": 0, "JOINTS_0": 3, "WEIGHTS_0": 4 }, "indices": 1 }]);
            })
        };
        // Where its own node is does not count.
        assert_eq!(gltf(&skinned(3), &mut alone()).unwrap().bounds(), [vec3(-1.0, 0.0, 7.0), vec3(0.0, 2.0, 7.0)]);
        assert_eq!(gltf(&skinned(2), &mut alone()).unwrap().bounds()[1].z, 0.0, "without enough weights it stays");
        assert_eq!(gltf(&skinned(9), &mut alone()).err(), Some(Broken));
    }

    #[test]
    fn a_first_vrm_is_turned_to_the_viewer() {
        let m = gltf(&small(|j| j["extensions"] = json!({ "VRM": {} })), &mut alone()).unwrap();
        assert!((m.bounds()[0].z + 1.0).abs() < 1e-5 && m.bounds()[0].x > 2.9, "{:?}", m.bounds());
    }

    #[test]
    fn what_a_glb_says_wrong_is_an_answer_not_a_crash() {
        let said = |f: &dyn Fn(&mut Value)| gltf(&small(f), &mut alone()).err();
        assert_eq!(said(&|j| j["accessors"][0]["count"] = json!(4_000_000_000u64)), Some(TooDetailed));
        assert_eq!(said(&|j| j["accessors"][0]["count"] = json!(4000)), Some(Broken));
        assert_eq!(said(&|j| j["accessors"][0]["byteOffset"] = json!(u64::MAX)), Some(Broken));
        assert_eq!(said(&|j| j["bufferViews"][0]["byteOffset"] = json!(u64::MAX - 3)), Some(Broken));
        assert_eq!(said(&|j| j["accessors"][0]["type"] = json!("VEC9")), Some(Broken));
        assert_eq!(said(&|j| j["nodes"][1]["mesh"] = json!(9)), Some(Broken));
        assert_eq!(said(&|j| j["meshes"][0]["primitives"] = json!([])), Some(Empty));
        assert_eq!(said(&|j| j["extensionsRequired"] = json!(["KHR_draco_mesh_compression"])), Some(Packed));
        assert_eq!(said(&|j| j["asset"]["version"] = json!("1.0")), Some(Packed));
        assert_eq!(said(&|j| j["buffers"][0]["uri"] = json!("../secret.bin")), Some(Gone));
        assert_eq!(said(&|j| j["nodes"][0]["scale"] = json!([0.0, 0.0, 0.0])), Some(Empty));
        // Nodes in a circle, a picture that is none, a material that is not there, indices past the end: the rest is still read.
        assert_eq!(said(&|j| j["nodes"][1]["children"] = json!([0, 1, 77])), None);
        assert_eq!(said(&|j| j["images"][0]["bufferView"] = json!(0)), None);
        assert_eq!(said(&|j| j["meshes"][0]["primitives"][0]["material"] = json!(44)), None);
        assert_eq!(said(&|j| j["accessors"][1]["byteOffset"] = json!(0)), None);
        // The same mesh over and over.
        assert_eq!(
            said(&|j| {
                j["nodes"] = (0..MOST_VERTICES / 6 + 1).map(|_| json!({ "mesh": 0 })).collect();
                j["scenes"] = json!([]);
            }),
            Some(TooDetailed)
        );
        assert_eq!(gltf(b"", &mut alone()).err(), Some(Broken));
        assert_eq!(gltf(b"[1,2]", &mut alone()).err(), Some(Broken));
    }

    #[test]
    fn a_file_cut_short_or_spoilt_never_crashes() {
        let whole = small(|_| {});
        for n in 0..whole.len() {
            let _ = gltf(&whole[..n], &mut alone());
        }
        for i in 0..whole.len() {
            let mut bad = whole.clone();
            bad[i] ^= 0x15;
            let _ = gltf(&bad, &mut alone());
        }
        let cube = OBJ.as_bytes();
        for n in 0..cube.len() {
            let _ = ufbx_file(&cube[..n], true, "none", &mut alone());
        }
        for i in 0..cube.len() {
            let mut bad = cube.to_vec();
            bad[i] ^= 0x15;
            let _ = ufbx_file(&bad, true, "none", &mut alone());
        }
        let fbx = fbx();
        for i in 0..fbx.len() {
            let mut bad = fbx.clone();
            bad[i] ^= 0x15;
            let _ = ufbx_file(&bad, false, "none", &mut alone());
            let _ = ufbx_file(&fbx[..i], false, "none", &mut alone());
        }
    }

    const OBJ: &str = "mtllib some/where/stuff.mtl\nv 0 0 0\nv 1 0 0\nv 1 2 0\nv 0 2 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl skin\nf 1/1 2/2 3/3 4/4\nusemtl plain\nf 1 3 2\n";
    fn fbx() -> Vec<u8> {
        b"; FBX 7.4.0 project file\nFBXHeaderExtension:  {\n\tFBXVersion: 7400\n}\nGlobalSettings:  {\n\tVersion: 1000\n\tProperties70:  {\n\t\tP: \"UpAxis\", \"int\", \"Integer\", \"\",2\n\t\tP: \"UpAxisSign\", \"int\", \"Integer\", \"\",1\n\t\tP: \"FrontAxis\", \"int\", \"Integer\", \"\",1\n\t\tP: \"FrontAxisSign\", \"int\", \"Integer\", \"\",-1\n\t\tP: \"CoordAxis\", \"int\", \"Integer\", \"\",0\n\t\tP: \"CoordAxisSign\", \"int\", \"Integer\", \"\",1\n\t}\n}\nObjects:  {\n\tGeometry: 1000, \"Geometry::\", \"Mesh\" {\n\t\tVertices: *12 {\n\t\t\ta: 0,0,0,1,0,0,1,0,2,0,0,2\n\t\t}\n\t\tPolygonVertexIndex: *4 {\n\t\t\ta: 0,1,2,-4\n\t\t}\n\t}\n\tModel: 2000, \"Model::Card\", \"Mesh\" {\n\t\tVersion: 232\n\t}\n}\nConnections:  {\n\tC: \"OO\",1000,2000\n\tC: \"OO\",2000,0\n}\n".to_vec()
    }

    #[test]
    fn an_fbx_that_stands_on_z_is_turned_upright() {
        let m = ufbx_file(&fbx(), false, "card", &mut alone()).unwrap();
        assert_eq!(m.indices.len(), 6);
        let [a, b] = m.bounds();
        assert!(a.distance(vec3(-1.0, 0.0, 0.0)) < 1e-4 && b.distance(vec3(0.0, 2.0, 0.0)) < 1e-4, "{a} {b}");
        assert_eq!(ufbx_file(b"", false, "", &mut alone()).err().map(|e| e == Empty || e == Broken), Some(true));
        assert!(ufbx_file(b"nothing of the kind", false, "", &mut alone()).is_err());
    }

    #[test]
    fn files_are_read_with_what_lies_beside_them() {
        let at = folder("model-file");
        std::fs::write(at.join("one.obj"), OBJ).unwrap();
        std::fs::write(at.join("stuff.mtl"), "newmtl skin\nKd 0 0 0\nmap_Kd C:\\some\\where\\skin.png\nnewmtl plain\nKd 0.2 0.4 0.6\n").unwrap();
        std::fs::write(at.join("skin.png"), png()).unwrap();
        let m = read(&at.join("one.obj")).unwrap();
        assert_eq!((m.indices.len(), m.parts.len()), (9, 2));
        assert!(m.materials[m.parts[0].1].picture.is_some() && m.materials[m.parts[0].1].color == Vec4::ONE);
        assert!((m.materials[m.parts[1].1].color - vec4(0.2, 0.4, 0.6, 1.0)).abs().max_element() < 1e-5);
        // Its v goes up, a picture's rows go down.
        let low = m.positions.iter().position(|p| p.length() < 1e-6).unwrap();
        assert_eq!(m.uvs[low], Vec2::new(0.0, 1.0));

        std::fs::create_dir_all(at.join("a folder")).unwrap();
        let glb = small(|_| {});
        let (text, bin) = super::glb(&glb).unwrap();
        let mut j: Value = serde_json::from_slice(text).unwrap();
        j["buffers"][0]["uri"] = json!("a%20folder/it.bin");
        std::fs::write(at.join("a folder/it.bin"), bin.unwrap()).unwrap();
        std::fs::write(at.join("two.GLTF"), serde_json::to_vec(&j).unwrap()).unwrap();
        assert_eq!(read(&at.join("two.GLTF")).unwrap().indices.len(), 6);
        j["buffers"][0]["uri"] = json!(format!("data:application/octet-stream;base64,{}", base64::engine::general_purpose::STANDARD.encode(bin.unwrap())));
        std::fs::write(at.join("three.gltf"), serde_json::to_vec(&j).unwrap()).unwrap();
        assert_eq!(read(&at.join("three.gltf")).unwrap().indices.len(), 6);

        assert_eq!(read(&at.join("none.glb")).err(), Some(Gone));
        assert_eq!(read(&at.join("skin.png")).err(), Some(Kind));
        assert_eq!(read(&at).err(), Some(Kind));
        let large = std::fs::File::create(at.join("large.glb")).unwrap();
        large.set_len(LARGEST + 1).unwrap();
        assert_eq!(read(&at.join("large.glb")).err(), Some(TooLarge));
        drop(large);
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn too_many_triangles_are_said_to_be() {
        let mut s = String::from("v 0 0 0\nv 1 0 0\nv 0 1 0\n");
        s.push_str(&"f 1 2 3\n".repeat(MOST_TRIANGLES + 1));
        assert_eq!(ufbx_file(s.as_bytes(), true, "", &mut alone()).err(), Some(TooDetailed));
    }
}
