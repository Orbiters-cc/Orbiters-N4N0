//! The things that are meshes ([`MeshProp`]) on the graphics card. There is nothing of it until an animation brings one, and
//! nothing a while after the last.
use crate::frame::Frame;
use crate::pictures;
use crate::player::Player;
use crate::stage::{Pipes, bound, buffer};
use crate::thing::{Mesh, MeshProp};
use glam::{Mat4, Vec3, Vec4};
use std::ops::Range;

/// Parts of meshes in one picture.
const PARTS: usize = 64;
/// Pictures drawn without it after which one is let go of.
const FORGET: u64 = 90;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MeshU {
    m: Mat4,
    color: Vec4,
    glow: Vec4,
    params: Vec4,
    bends: [[Vec4; 3]; 4],
    dents: [[Vec4; 2]; 4],
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct MeshCorner {
    pos: Vec3,
    normal: Vec3,
    uv: [f32; 2],
    color: Vec4,
}

struct Known {
    mesh: u64,
    /// [`Mesh::web`]: what is in `i`.
    web: u64,
    /// Whose it is: a cloth is a new mesh every frame, and takes the place of its last one.
    key: u64,
    v: wgpu::Buffer,
    i: wgpu::Buffer,
    size: [usize; 2],
    last: u64,
}
/// One part of one mesh: which, its picture, its triangles, how clear.
struct Drawn {
    known: usize,
    picture: Option<usize>,
    range: Range<u32>,
    opacity: f32,
}

pub(crate) struct Meshes {
    data: wgpu::Buffer,
    bind: wgpu::BindGroup,
    white: wgpu::BindGroup,
    known: Vec<Known>,
    pictures: Vec<(u64, wgpu::BindGroup, u64)>,
    frame: u64,
    /// Corners on their way to the card.
    corners: Vec<MeshCorner>,
    drawn: Vec<Drawn>,
    pub glows: bool,
}

fn pictured(d: &wgpu::Device, pipes: &Pipes, view: &wgpu::TextureView) -> wgpu::BindGroup {
    bound(d, "character thing", &pipes.picture, &[wgpu::BindingResource::TextureView(view), wgpu::BindingResource::Sampler(&pipes.repeat)])
}

impl Meshes {
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, pipes: &Pipes) -> Self {
        let data = buffer(d, "character meshes", size_of::<MeshU>() * PARTS, wgpu::BufferUsages::STORAGE);
        let white = pictures::upload(d, q, "character white", vec![255; 4], (1, 1), wgpu::TextureFormat::Rgba8UnormSrgb);
        Self {
            bind: bound(d, "character meshes", &pipes.things, &[data.as_entire_binding()]),
            white: pictured(d, pipes, &white),
            data,
            known: vec![],
            pictures: vec![],
            frame: 0,
            corners: vec![],
            drawn: vec![],
            glows: false,
        }
    }

    /// None of them is needed any more.
    pub fn is_idle(&self) -> bool {
        self.known.is_empty() && self.pictures.is_empty()
    }

    fn find(&mut self, d: &wgpu::Device, q: &wgpu::Queue, m: &Mesh, key: u64) -> usize {
        let now = self.frame;
        if let Some(k) = self.known.iter().position(|k| k.mesh == m.id) {
            self.known[k].last = now;
            return k;
        }
        let mut corners = std::mem::take(&mut self.corners);
        corners.clear();
        corners.extend((0..m.positions.len()).map(|i| MeshCorner {
            pos: m.positions[i],
            normal: m.normals[i],
            uv: m.uvs.get(i).map_or([0.5; 2], |u| u.to_array()),
            color: m.colors.get(i).copied().unwrap_or(Vec4::ONE),
        }));
        let size = [corners.len(), m.indices.len()];
        let k = self.known.iter().position(|k| k.key == key && k.size == size && k.last < now).unwrap_or_else(|| {
            let v = buffer(d, "character thing", size_of_val(corners.as_slice()), wgpu::BufferUsages::VERTEX);
            let i = buffer(d, "character thing", size_of_val(m.indices.as_slice()), wgpu::BufferUsages::INDEX);
            self.known.push(Known { mesh: 0, web: 0, key, v, i, size, last: now });
            self.known.len() - 1
        });
        let known = &mut self.known[k];
        q.write_buffer(&known.v, 0, bytemuck::cast_slice(&corners));
        if known.web != m.web {
            q.write_buffer(&known.i, 0, bytemuck::cast_slice(&m.indices));
        }
        (known.mesh, known.web, known.last) = (m.id, m.web, now);
        // (A large model comes once: its room is not kept.)
        if corners.len() <= 8192 {
            self.corners = corners;
        }
        k
    }

    /// Sends what the frame's meshes need, and says where the corners of what can be seen are, in metres.
    pub fn gather(&mut self, d: &wgpu::Device, q: &wgpu::Queue, pipes: &Pipes, p: &Player, f: &Frame) -> Vec<Vec3> {
        let u = p.rig.unit;
        self.frame += 1;
        let now = self.frame;
        self.known.retain(|k| k.last + FORGET > now);
        self.pictures.retain(|p| p.2 + FORGET > now);
        self.drawn.clear();
        self.glows = false;
        let (mut data, mut corners) = (vec![], vec![]);
        // What cannot be seen yet is made ready all the same: a large one takes longer than a frame.
        for thing in f.meshes.iter().filter(|t| !t.mesh.indices.is_empty()) {
            let mesh = &thing.mesh;
            let known = self.find(d, q, mesh, thing.key);
            let base = thing.on.map_or(Mat4::from_scale(Vec3::splat(u)), |on| {
                let (at, turn) = p.part_at(on, 0.0);
                Mat4::from_scale_rotation_translation(Vec3::splat(u), turn, at)
            });
            let m = base * thing.matrix();
            if thing.opacity > 0.003 {
                let [a, b] = mesh.bounds();
                let more = (b - a) * 0.06;
                let ends = [a - more, b + more];
                for k in 0..8usize {
                    let c = Vec3::new(ends[k & 1].x, ends[k >> 1 & 1].y, ends[k >> 2].z);
                    corners.extend([m.transform_point3(c), m.transform_point3(thing.shaped(c))]);
                }
            }
            for (range, k) in &mesh.parts {
                if data.len() >= PARTS || range.is_empty() {
                    continue;
                }
                let stuff = &mesh.materials[*k];
                let picture = stuff.picture.as_ref().and_then(|pic| {
                    if let Some(k) = self.pictures.iter().position(|p| p.0 == pic.id) {
                        self.pictures[k].2 = now;
                        return Some(k);
                    }
                    let view = pictures::upload_levels(d, q, "character thing", &pic.levels, wgpu::TextureFormat::Rgba8UnormSrgb)?;
                    self.pictures.push((pic.id, pictured(d, pipes, &view), now));
                    Some(self.pictures.len() - 1)
                });
                let opacity = thing.opacity * stuff.color.w;
                if opacity <= 0.003 {
                    continue;
                }
                self.glows |= stuff.glow.max_element() > 0.8;
                data.push(uniform(
                    thing,
                    m,
                    (stuff.color.truncate() * thing.color).extend(opacity),
                    stuff.glow,
                    Vec4::new(stuff.rough, stuff.metal, stuff.cut, stuff.plush),
                ));
                self.drawn.push(Drawn { known, picture, range: range.clone(), opacity });
            }
        }
        if !data.is_empty() {
            q.write_buffer(&self.data, 0, bytemuck::cast_slice(&data));
        }
        corners
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, with: &wgpu::RenderPipeline, which: impl Fn(f32) -> bool) {
        for (n, m) in self.drawn.iter().enumerate().filter(|(_, m)| which(m.opacity)) {
            let k = &self.known[m.known];
            pass.set_pipeline(with);
            pass.set_bind_group(1, &self.bind, &[]);
            pass.set_bind_group(2, m.picture.map_or(&self.white, |p| &self.pictures[p].1), &[]);
            pass.set_vertex_buffer(0, k.v.slice(..));
            pass.set_index_buffer(k.i.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(m.range.clone(), 0, n as u32..n as u32 + 1);
        }
    }
}

fn uniform(t: &MeshProp, m: Mat4, color: Vec4, glow: Vec3, params: Vec4) -> MeshU {
    MeshU {
        m,
        color,
        glow: glow.extend(0.0),
        params,
        bends: t.bends.map(|b| [b.at.extend(0.0), b.out.normalize_or(Vec3::Y).extend(b.soft), b.turn.extend(0.0)]),
        dents: t.dents.map(|d| [d.at.extend(d.reach), d.push.extend(0.0)]),
    }
}
