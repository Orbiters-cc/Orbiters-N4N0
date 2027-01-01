//! One blend shape of the avatar that a person moves by hand. The graphics card works it out, only when it is another than before, and
//! writes it into the avatar's own corners: whatever draws the avatar draws it so from then on, and nothing is done for it any more.
//!
//! What a shape does ([`Bent`]) is made on a worker, and told how much of it there is ([`Bent::to`]) in no time. Each time it is worked
//! out from the corners without it, so that nothing adds up however long it is moved.
use super::{Pipes, Stage, bound, buffer, watched};
use crate::format::Mesh;
use crate::mesh::{Laid, Vertex};
use glam::Vec3;
use std::sync::Arc;

/// A corner that a shape moves, in its mesh's own terms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moves {
    pub corner: u32,
    /// Where it is and how it is turned with nothing of the shape, and everything else that is on.
    pub at: Vec3,
    pub normal: Vec3,
    /// What all of the shape adds to those.
    pub by: Vec3,
    pub turn: Vec3,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Corner {
    at: Vec3,
    corner: u32,
    by: Vec3,
    a: f32,
    normal: Vec3,
    b: f32,
    turn: Vec3,
    c: f32,
}

/// Corners the graphics card does at a time (`bend.wgsl`).
const GROUP: usize = 64;

/// The program for it, once for every avatar on a device.
pub(super) struct Bends {
    layout: wgpu::BindGroupLayout,
    pipe: wgpu::ComputePipeline,
}

/// Whether an avatar of so many corners can be moved so by this graphics card.
pub(super) fn can(d: &wgpu::Device, corners: usize) -> bool {
    let l = d.limits();
    l.max_storage_buffers_per_shader_stage >= 2 && l.max_compute_workgroup_size_x as usize >= GROUP && ((corners * size_of::<Vertex>()) as u64) <= l.max_storage_buffer_binding_size.into()
}

impl Bends {
    fn new(d: &wgpu::Device) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let storage = |read_only| wgpu::BufferBindingType::Storage { read_only };
        let label = Some("character bend");
        let entries = [entry(0, wgpu::BufferBindingType::Uniform), entry(1, storage(true)), entry(2, storage(false))];
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label, entries: &entries });
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label, source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/bend.wgsl").into()) });
        let of = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label, bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipe = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label,
            layout: Some(&of),
            module: &module,
            entry_point: Some("bend"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { layout, pipe }
    }
}

/// An avatar that stands there, for a worker that makes what a shape of it does.
#[derive(Clone)]
pub struct Bendable {
    pipes: Arc<Pipes>,
    vertices: wgpu::Buffer,
    laid: Arc<[Option<Laid>]>,
    bones: usize,
}

/// Why a shape is not moved here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    /// Another mesh stands there than the one the shape was read of: the avatar was kept before its project had it anew.
    Another,
    /// The graphics card does not do it.
    Card(&'static str),
}

impl No {
    pub fn why(self) -> &'static str {
        match self {
            Self::Another => "another mesh stands there",
            Self::Card(why) => why,
        }
    }
}

/// A shape on the graphics card.
pub struct Bent {
    pipes: Arc<Pipes>,
    weight: wgpu::Buffer,
    bind: wgpu::BindGroup,
    groups: u32,
    /// How far its corners go, by the bones that hold them: those that hold them well, and all.
    reach: Boxes,
    casts: Boxes,
}
type Boxes = Vec<Option<[Vec3; 2]>>;

impl Stage {
    /// None: this graphics card cannot, or this avatar is not for it.
    pub fn bendable(&self) -> Option<Bendable> {
        Some(Bendable { pipes: self.pipes.clone(), vertices: self.vertices.clone(), laid: self.laid.clone()?, bones: self.bones })
    }

    /// It is about to be moved by this one: its picture has room for that.
    pub fn makes_room(&mut self, b: &Bent) {
        for (all, more) in [(&mut self.reach, &b.reach), (&mut self.casts, &b.casts)] {
            for (a, m) in all.iter_mut().zip(more) {
                if let Some(m) = m {
                    *a = Some(a.map_or(*m, |a| [a[0].min(m[0]), a[1].max(m[1])]));
                }
            }
        }
    }
}

impl Bendable {
    /// What a shape does to the avatar's mesh `k`, which is `mesh`. On a worker. Refused, it says why: by the graphics card, or as
    /// nothing of it is to be moved.
    pub fn bent(&self, d: &wgpu::Device, q: &wgpu::Queue, k: usize, mesh: &Mesh, moves: &[Moves]) -> Result<Bent, No> {
        use wgpu::BufferUsages as U;
        let laid = self.laid.get(k).copied().flatten().ok_or(No::Another)?;
        let (n, bytes) = (mesh.positions.len(), size_of_val(moves) as u64);
        let l = d.limits();
        let fits = moves.len().div_ceil(GROUP) as u64 <= l.max_compute_workgroups_per_dimension.into() && bytes / size_of::<Moves>() as u64 * size_of::<Corner>() as u64 <= l.max_storage_buffer_binding_size.into();
        // (Were it another mesh than the one that stands there, its corners would be somebody else's.)
        let there = laid.corners as usize == n;
        if !there || moves.iter().any(|m| m.corner as usize >= n) {
            return Err(No::Another);
        }
        if moves.is_empty() || !fits {
            return Err(No::Card(if fits { "nothing of it moves" } else { "too many corners for this graphics card" }));
        }
        let sound = |v: Vec3| if v.is_finite() { v } else { Vec3::ZERO };
        let (mut reach, mut casts): (Boxes, Boxes) = (vec![None; self.bones], vec![None; self.bones]);
        let mut corners = Vec::with_capacity(moves.len());
        for m in moves {
            let (at, by) = (sound(laid.at.transform_point3(m.at)), sound(laid.at.transform_vector3(m.by)));
            corners.push(Corner { at, corner: laid.first + m.corner, by, a: 0.0, normal: sound(laid.at.transform_vector3(m.normal)), b: 0.0, turn: sound(laid.at.transform_vector3(m.turn)), c: 0.0 });
            let (joints, weights) = (mesh.joints[m.corner as usize], mesh.weights[m.corner as usize]);
            for (j, w) in joints.into_iter().zip(weights).filter(|(_, w)| *w > 0.0) {
                let bone = usize::from(laid.bones) + usize::from(j);
                for (all, least) in [(&mut reach, 0.2), (&mut casts, 0.0)] {
                    if let Some(b) = all.get_mut(bone).filter(|_| w > least) {
                        let b = b.get_or_insert([at, at]);
                        *b = [b[0].min(at).min(at + by), b[1].max(at).max(at + by)];
                    }
                }
            }
        }
        let bends = self.pipes.bends.get_or_init(|| watched(d, || Bends::new(d)).map_err(|_| "its program is refused")).as_ref().map_err(|e| No::Card(*e))?;
        let (weight, bind) = watched(d, || {
            let weight = buffer(d, "character bend", 16, U::UNIFORM);
            let all = buffer(d, "character bend corners", corners.len() * size_of::<Corner>(), U::STORAGE);
            q.write_buffer(&all, 0, bytemuck::cast_slice(&corners));
            let bind = bound(d, "character bend", &bends.layout, &[weight.as_entire_binding(), all.as_entire_binding(), self.vertices.as_entire_binding()]);
            (weight, bind)
        })
        .map_err(|_| No::Card("its memory is refused"))?;
        Ok(Bent { pipes: self.pipes.clone(), weight, bind, groups: moves.len().div_ceil(GROUP) as u32, reach, casts })
    }
}

impl Bent {
    /// So much of it is on the avatar from the next picture on. `false`: the graphics card has lost what it needs for that.
    pub fn to(&self, d: &wgpu::Device, q: &wgpu::Queue, weight: f32) -> bool {
        let Some(bends) = self.pipes.bends.get().and_then(|b| b.as_ref().ok()) else { return false };
        q.write_buffer(&self.weight, 0, bytemuck::cast_slice(&[weight, 0.0, 0.0, 0.0]));
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("character bend") });
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("character bend"), timestamp_writes: None });
        pass.set_pipeline(&bends.pipe);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.dispatch_workgroups(self.groups, 1, 1);
        drop(pass);
        q.submit([enc.finish()]);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{Character, Shape};
    use crate::light::Light;
    use crate::made_up::{Build, character};
    use crate::stage::{Shot, tests::device};

    /// The body wider in front than it was made, by a shape of so much weight. (Its soles stay where they are: it stands on them.)
    fn wide(weight: f32) -> (Character, usize) {
        let mut c = character(Build::HUMAN);
        let k = (0..c.meshes.len()).max_by_key(|k| c.meshes[*k].positions.len()).unwrap();
        let m = &mut c.meshes[k];
        let (low, high) = m.positions.iter().fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p.y), a.1.max(p.y)));
        let belly = |i: &usize| (0.5..0.7).contains(&((m.positions[*i].y - low) / (high - low))) && m.normals[*i].z.abs() > 0.4;
        let offsets = (0..m.positions.len()).filter(belly).map(|i| (i as u32, m.normals[i] * 0.12, Vec3::Y * 0.8)).collect();
        m.shapes.push(Shape { name: "Wide".into(), offsets, weight });
        (c, k)
    }

    /// Moved by hand, the avatar looks as one that was made so, everywhere; and moved back it is as it was, however often it was moved.
    #[test]
    fn a_shape_moved_by_hand_looks_as_one_that_is_worn() {
        let Some((d, q)) = device() else { return };
        let pipes = Arc::new(Pipes::new(&d));
        let shot = Shot { page: [400.0, 400.0], x: 200.0, floor: 380.0, tall: 340.0 };
        let made = |weight| Stage::new(&d, &q, pipes.clone(), &wide(weight).0, &|| false).unwrap().unwrap();
        let seen = |(stage, player): &mut (Stage, crate::player::Player)| {
            player.seek(4.0);
            stage.taken(&d, &q, player, &Light::default(), &shot).unwrap()
        };
        // How many pixels are not the same.
        let other = |a: &[u8], b: &[u8]| a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 3)).count();
        // (In one pose: a wider avatar holds its arms a little further out.)
        let (plain, worn) = (seen(&mut made(0.0)), seen(&mut (made(0.7).0, made(0.0).1)));
        assert!(other(&plain, &worn) > 500, "{}", other(&plain, &worn));
        let mut it = made(0.0);
        let (c, k) = wide(0.0);
        let mesh = &c.meshes[k];
        let moves: Vec<Moves> = mesh.shapes.last().unwrap().offsets.iter().map(|&(i, by, turn)| Moves { corner: i, at: mesh.positions[i as usize], normal: mesh.normals[i as usize], by, turn }).collect();
        let bendable = it.0.bendable().unwrap();
        let bent = bendable.bent(&d, &q, k, mesh, &moves).unwrap();
        it.0.makes_room(&bent);
        assert_eq!(other(&seen(&mut it), &plain), 0, "nothing of it is on yet");
        (0..50).for_each(|i| assert!(bent.to(&d, &q, i as f32 / 50.0)));
        assert!(bent.to(&d, &q, 0.7));
        let moved = seen(&mut it);
        let most = moved.iter().zip(&worn).map(|(a, b)| a.abs_diff(*b)).max();
        assert!(other(&moved, &worn) < 20, "{} are not the same, by {most:?} at the most", other(&moved, &worn));
        assert!(bent.to(&d, &q, 0.0));
        assert_eq!(other(&seen(&mut it), &plain), 0);
        // A mesh that is not this one is never written over another's corners.
        assert!(bendable.bent(&d, &q, c.meshes.len(), mesh, &moves).is_err() && bendable.bent(&d, &q, k, mesh, &[]).is_err());
    }
}
