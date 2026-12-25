//! A capture's lights on the GPU (crate::lights has them on the processor, for everything made from a capture): the same maths in shaders/lights.wgsl,
//! so that a view shows a light while it is dragged, and the lamps with their flares over the finished view (shaders/lamps.wgsl).
//!
//! The colours are written into the splats' own buffer when a light changes. A frame with lamps costs one small pass more, a view without lights nothing:
//! nothing of this exists there.

use crate::camera::Camera;
use crate::gaussians::PACKED;
use crate::gpu::Gpu;
use crate::lights::{Lights, Spot, Surface, MAX, SHADOW};
use bytemuck::{Pod, Zeroable};
use std::sync::Arc;
use wgpu::util::DeviceExt as _;

/// What a view presents its splats into, and the lamps are drawn over.
const TARGET: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// lights.wgsl's Spot and Lights.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct SpotUniform {
    at: [f32; 3],
    reach: f32,
    linear: [f32; 3],
    power: f32,
    encoded: [f32; 3],
    flare: f32,
    size: f32,
    shadows: u32,
    moved: u32,
    map: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct LightsUniform {
    own: f32,
    count: u32,
    splats: u32,
    pad: u32,
    spots: [SpotUniform; MAX],
}

/// The pipelines, made once for a device (away from a frame: they take a moment).
pub struct Kernels {
    shadow: wgpu::ComputePipeline,
    shade: wgpu::ComputePipeline,
    lamps: wgpu::RenderPipeline,
}

impl Kernels {
    pub fn new(device: &wgpu::Device) -> Self {
        let lights = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("lights"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/lights.wgsl").into()) });
        // One layout for both: a pass over all splats reads the same buffers.
        let entry = |binding: u32, ty: wgpu::BufferBindingType| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let (read, write) = (wgpu::BufferBindingType::Storage { read_only: true }, wgpu::BufferBindingType::Storage { read_only: false });
        let group = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("lights"),
            entries: &[entry(0, wgpu::BufferBindingType::Uniform), entry(1, write), entry(2, read), entry(3, write), entry(4, read)],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("lights"), bind_group_layouts: &[Some(&group)], immediate_size: 0 });
        let compute = |name: &str| device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(name), layout: Some(&layout), module: &lights, entry_point: Some(name), compilation_options: Default::default(), cache: None });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("lamps"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/lamps.wgsl").into()) });
        let screen = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrc, operation: wgpu::BlendOperation::Add };
        let kept = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let lamps = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lamps"),
            layout: None,
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vertex"), buffers: &[], compilation_options: Default::default() },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fragment"),
                targets: &[Some(wgpu::ColorTargetState { format: TARGET, blend: Some(wgpu::BlendState { color: screen, alpha: kept }), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { shadow: compute("shadow"), shade: compute("shade"), lamps }
    }
}

/// The lights of the splats one renderer shows.
pub struct Relit {
    device: wgpu::Device,
    queue: wgpu::Queue,
    kernels: Arc<Kernels>,
    splats: usize,
    uniform: wgpu::Buffer,
    maps: wgpu::Buffer,
    gone: wgpu::Buffer,
    /// What `gone` holds.
    bits: Vec<u32>,
    view: wgpu::Buffer,
    group: wgpu::BindGroup,
    lamps: wgpu::BindGroup,
    /// What each map was made for; the lamps the colours are lit by, the map of each, and the capture's own light.
    mapped: [Map; MAX],
    spots: Vec<Spot>,
    map_of: Vec<usize>,
    own: f32,
}

/// Where a lamp was when it last looked around itself, if it did, and whether splats were hidden or shown since.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Map {
    at: Option<[f32; 3]>,
    old: bool,
}

impl Map {
    fn is_of(&self, at: [f32; 3]) -> bool {
        self.at == Some(at) && !self.old
    }

    /// How far from `at` it was made (metres).
    fn far(&self, at: [f32; 3]) -> f32 {
        self.at.map_or(f32::INFINITY, |m| (0..3).map(|i| (m[i] - at[i]).powi(2)).sum::<f32>().sqrt())
    }
}

/// A lamp moved by less than this (metres) keeps the shadows of where it was until it looked around itself again ([`Relit::set_soon`]).
const NEAR: f32 = 0.25;

impl Relit {
    /// For the splats uploaded to `gpu` on `device`, whose surfaces are `surface` (the same splats in the same order; none otherwise).
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, kernels: Arc<Kernels>, gpu: &Gpu, surface: &Surface) -> Option<Self> {
        let (params, splats) = gpu.splats_buffer()?;
        if splats == 0 || splats != surface.skins.len() || params.size() < (splats * PACKED * 4) as u64 {
            return None;
        }
        let buffer = |label: &str, size: usize, usage: wgpu::BufferUsages| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: size as u64, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let uniform = buffer("lights", std::mem::size_of::<LightsUniform>(), wgpu::BufferUsages::UNIFORM);
        let view = buffer("lamps' view", 96, wgpu::BufferUsages::UNIFORM); // i18n: not shown
        let maps = buffer("lamps' maps", MAX * SHADOW * SHADOW * 4, wgpu::BufferUsages::STORAGE); // i18n: not shown
        let gone = buffer("splats that are gone", splats.div_ceil(32).max(4) * 4, wgpu::BufferUsages::STORAGE); // i18n: not shown
        let skins = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("surfaces"), contents: bytemuck::cast_slice(&surface.skins), usage: wgpu::BufferUsages::STORAGE });
        let bind = |layout: &wgpu::BindGroupLayout, buffers: &[&wgpu::Buffer]| {
            let entries: Vec<_> = buffers.iter().enumerate().map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() }).collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("lights"), layout, entries: &entries })
        };
        let group = bind(&kernels.shade.get_bind_group_layout(0), &[&uniform, params, &skins, &maps, &gone]);
        let lamps = bind(&kernels.lamps.get_bind_group_layout(0), &[&uniform, &view, &maps]);
        Some(Self { device: device.clone(), queue: queue.clone(), kernels, splats, uniform, maps, gone, bits: vec![0; splats.div_ceil(32).max(4)], view, group, lamps, mapped: Default::default(), spots: Vec::new(), map_of: Vec::new(), own: 1.0 })
    }

    /// Which splats are left out (crate::gpu::Gpu::set_marks's bytes: 2 to 127): they stand in no light's way from the next [`Relit::set`] on.
    /// Whether that changes anything (a selection alone does not).
    pub fn set_marks(&mut self, marks: &[u8]) -> bool {
        let mut bits = vec![0u32; self.splats.div_ceil(32).max(4)];
        for (i, _) in marks.iter().take(self.splats).enumerate().filter(|(_, m)| (2..128).contains(*m)) {
            bits[i / 32] |= 1 << (i % 32);
        }
        if bits == self.bits {
            return false;
        }
        self.queue.write_buffer(&self.gone, 0, bytemuck::cast_slice(&bits));
        self.bits = bits;
        self.mapped.iter_mut().for_each(|m| m.old = true);
        true
    }

    /// Lights the splats: only the lamps that moved look around them again.
    pub fn set(&mut self, lights: &Lights) {
        self.take(lights);
        self.light(MAX);
    }

    /// Lights the splats at once, for a slow GPU: a lamp new where it is shines through everything until it looked around itself, which one
    /// lamp does at each [`Relit::go_on`]; one that moved a little keeps its shadows meanwhile, and looks around itself here.
    pub fn set_soon(&mut self, lights: &Lights) {
        self.take(lights);
        let one = (SHADOW * SHADOW * 4) as u64;
        let mut enc = self.device.create_command_encoder(&Default::default());
        let mut new = false;
        for (s, m) in self.spots.iter().zip(&self.map_of) {
            if self.mapped[*m].far(s.at) >= NEAR {
                enc.clear_buffer(&self.maps, *m as u64 * one, Some(one));
                self.mapped[*m] = Map::default();
                new = true;
            }
        }
        self.queue.submit([enc.finish()]);
        self.light(usize::from(!new));
    }

    /// Whether lamps have yet to look around themselves ([`Relit::set_soon`]).
    pub fn behind(&self) -> bool {
        self.spots.iter().zip(&self.map_of).any(|(s, m)| !self.mapped[*m].is_of(s.at))
    }

    /// Has the next lamp look around itself, and lights the splats with what it saw.
    pub fn go_on(&mut self) {
        self.light(1);
    }

    fn take(&mut self, lights: &Lights) {
        (self.spots, self.own) = (lights.spots(), lights.own_light());
        // Each its own map, whatever its place in the list (with one taken away the others need not look around themselves again): the one made
        // where it is, then the nearest to it.
        let mut free: Vec<usize> = (0..MAX).collect();
        let mut map_of = vec![None; self.spots.len()];
        for within in [0.0, NEAR, f32::INFINITY] {
            for (s, own) in self.spots.iter().zip(&mut map_of).filter(|(_, own)| own.is_none()) {
                let far = |m: &usize| self.mapped[*m].far(s.at);
                if let Some(i) = (0..free.len()).min_by(|a, b| far(&free[*a]).total_cmp(&far(&free[*b]))).filter(|i| far(&free[*i]) <= within) {
                    *own = Some(free.swap_remove(i));
                }
            }
        }
        self.map_of = map_of.into_iter().flatten().collect();
    }

    /// Lights the splats, after at most `most` of the lamps that have to look around themselves did (those that never did first).
    fn light(&mut self, most: usize) {
        let mut due: Vec<usize> = (0..self.spots.len()).filter(|k| !self.mapped[self.map_of[*k]].is_of(self.spots[*k].at)).collect();
        due.sort_by_key(|k| self.mapped[self.map_of[*k]].at.is_some());
        due.truncate(most);
        let mut u = LightsUniform { own: self.own, count: self.spots.len() as u32, splats: self.splats as u32, ..Default::default() };
        let mut enc = self.device.create_command_encoder(&Default::default());
        let one = (SHADOW * SHADOW * 4) as u64;
        let moved = !due.is_empty();
        for (k, s) in self.spots.iter().enumerate() {
            let (again, m) = (due.contains(&k), self.map_of[k]);
            if again {
                enc.clear_buffer(&self.maps, m as u64 * one, Some(one));
                self.mapped[m] = Map { at: Some(s.at), old: false };
            }
            u.spots[k] = SpotUniform { at: s.at, reach: s.reach, linear: s.linear, power: s.power, encoded: s.encoded, flare: s.flare, size: s.size, shadows: u32::from(s.shadows), moved: u32::from(again), map: m as u32 };
        }
        self.queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        let groups = self.splats.div_ceil(256);
        let (x, y) = if groups <= 65_535 { (groups as u32, 1) } else { (65_535, groups.div_ceil(65_535) as u32) };
        for (kernel, runs) in [(&self.kernels.shadow, moved), (&self.kernels.shade, true)] {
            if runs {
                let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("lights"), timestamp_writes: None });
                pass.set_pipeline(kernel);
                pass.set_bind_group(0, &self.group, &[]);
                pass.dispatch_workgroups(x, y, 1);
            }
        }
        self.queue.submit([enc.finish()]);
    }

    /// Draws the lamps and their flares over `target` (RGBA8, encoded; made with RENDER_ATTACHMENT), `camera`'s view already in it.
    pub fn draw(&self, camera: &Camera, target: &wgpu::TextureView) {
        if self.spots.is_empty() {
            return;
        }
        let (r, t, eye) = (camera.r, camera.t, camera.position());
        let row = |k: usize| [r[k][0], r[k][1], r[k][2], t[k]];
        let view: [[f32; 4]; 6] = [row(0), row(1), row(2), [camera.fx, camera.fy, camera.cx, camera.cy], [eye[0], eye[1], eye[2], 0.0], [camera.width as f32, camera.height as f32, 0.0, 0.0]];
        self.queue.write_buffer(&self.view, 0, bytemuck::cast_slice(&view));
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("lamps"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: target, resolve_target: None, depth_slice: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.kernels.lamps);
            pass.set_bind_group(0, &self.lamps, &[]);
            pass.draw(0..3, 0..self.spots.len() as u32);
        }
        self.queue.submit([enc.finish()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gaussians::{quat_from_z, Gaussians};
    use crate::gpu::{DeviceOptions, Target};
    use crate::lights::{colors, Lamp};

    /// Both files translate to every language a GPU of ours reads (no GPU needed).
    #[test]
    fn the_lights_kernels_validate_and_translate() {
        use naga::ShaderStage::*;
        for (code, entries) in [(include_str!("shaders/lights.wgsl"), [("shadow", Compute), ("shade", Compute)]), (include_str!("shaders/lamps.wgsl"), [("vertex", Vertex), ("fragment", Fragment)])] {
            let module = naga::front::wgsl::parse_str(code).unwrap_or_else(|e| panic!("{}", e.emit_to_string(code)));
            let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("{e:?}"));
            naga::back::spv::write_vec(&module, &info, &naga::back::spv::Options { lang_version: (1, 3), ..Default::default() }, None).expect("SPIR-V");
            for (entry, stage) in entries {
                let mut out = String::new();
                let options = naga::back::hlsl::Options { shader_model: naga::back::hlsl::ShaderModel::V6_6, ..Default::default() };
                let pipeline = naga::back::hlsl::PipelineOptions { entry_point: Some((stage, entry.into())) };
                naga::back::hlsl::Writer::new(&mut out, &options, &pipeline).write(&module, &info, None).unwrap_or_else(|e| panic!("{entry}: {e:?}"));
                let options = naga::back::msl::Options { lang_version: (3, 0), fake_missing_bindings: true, ..Default::default() };
                let pipeline = naga::back::msl::PipelineOptions { entry_point: Some((stage, entry.into())), ..Default::default() };
                naga::back::msl::write_string(&module, &info, &options, &pipeline).unwrap_or_else(|e| panic!("{entry}: {e:?}"));
            }
        }
        assert_eq!(std::mem::size_of::<LightsUniform>(), 16 + 64 * MAX);
    }

    /// A floor 6 m across with a wall and a plate over it, their splats turned and stretched a little each their own way.
    fn place() -> Gaussians {
        let mut g = Gaussians::default();
        let mut rng = fastrand::Rng::with_seed(7);
        let mut put = |p: [f32; 3], n: [f32; 3], color: [f32; 3]| {
            let mut jitter = |v: f32| v * (0.8 + 0.4 * rng.f32());
            let s = [jitter(0.045).ln(), jitter(0.03).ln(), jitter(0.002).ln()];
            g.push(p, s, quat_from_z(n), 3.0, color);
        };
        for x in -60..=60 {
            for z in -60..=60 {
                put([x as f32 * 0.05, 0.0, z as f32 * 0.05], [0.0, 1.0, 0.0], [0.35, 0.3, 0.28]);
            }
            for y in 1..=40 {
                put([x as f32 * 0.05, y as f32 * 0.05, 3.0], [0.0, 0.0, 1.0], [0.2, 0.25, 0.4]);
            }
        }
        for x in -8..=8 {
            for z in -8..=8 {
                put([x as f32 * 0.05, 1.0, z as f32 * 0.05], [0.0, 1.0, 0.0], [0.5; 3]);
            }
        }
        g
    }

    /// The view's lights are the outputs' lights: every splat's colour from the GPU against the processor's, with several lamps, after one moves,
    /// after a splat edit, and back to the colours as trained, bit for bit, without lights.
    #[test]
    fn the_gpus_lights_are_the_processors() {
        let Ok(gpu) = Gpu::with_options(DeviceOptions::default()) else { return };
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let mut g = place();
        g.colors[3] = [1.3, 1.0, -0.01];
        let surface = Surface::of(&g, &[[0.0, 2.5, -2.0], [1.0, 1.5, 0.0]]);
        let mut viewer = Gpu::renderer(device.clone(), queue.clone());
        viewer.upload(&g);
        let mut relit = Relit::new(&device, &queue, Arc::new(Kernels::new(&device)), &viewer, &surface).expect("lights");
        let a = Lamp { id: 1, at: [0.1, 2.0, 0.2], reach: 6.0, ..Default::default() };
        let b = Lamp { id: 2, at: [-2.0, 0.6, 1.5], color: [80, 120, 255], strength: 0.4, shadows: false, ..Default::default() };
        let mut lights = Lights { own: 0.7, lamps: vec![a, b] };
        let compare = |lights: &Lights, relit: &mut Relit, g: &Gaussians, of: &dyn Fn(usize) -> bool, what: &str| {
            relit.set(lights);
            let got = viewer.download_params().unwrap().colors;
            let want = colors(g, &surface, lights);
            let off: Vec<f32> = (0..g.len()).filter(|i| of(*i)).map(|i| (0..3).map(|c| (got[i][c] - want[i][c]).abs()).fold(0.0, f32::max)).collect();
            let wide = off.iter().filter(|d| **d > 0.02).count();
            // A tap on a texel's edge may fall on the other side: a few splats in a shadow's rim, never many.
            assert!(wide * 200 < off.len() && off.iter().sum::<f32>() / (off.len() as f32) < 0.001, "{what}: {wide} of {} differ, most {:?}", off.len(), off.iter().copied().fold(0.0, f32::max));
            got
        };
        let first = compare(&lights, &mut relit, &g, &|_| true, "two lamps");
        assert_ne!(first, g.colors);
        lights.lamps[0].at = [1.0, 1.8, -1.0];
        compare(&lights, &mut relit, &g, &|_| true, "one moved");
        // The plate deleted: its shadow goes with it.
        let plate = 121 * 121 + 121 * 40;
        let marks: Vec<u8> = (0..g.len()).map(|i| if i >= plate { 2 } else { 0 }).collect();
        assert!(relit.set_marks(&marks) && !relit.set_marks(&marks));
        let mut without = g.clone();
        for o in &mut without.opacity_logits[plate..] {
            *o = -40.0;
        }
        compare(&lights, &mut relit, &without, &|i| i < plate, "the plate gone");
        relit.set(&Lights::default());
        assert_eq!(viewer.download_params().unwrap().colors, g.colors, "as trained");
    }

    /// On a slow GPU a change shows at once and the shadows follow a lamp at a time: in the end the same colours, and nothing left to do.
    #[test]
    fn lights_shown_soon_end_as_those_shown_whole() {
        let Ok(gpu) = Gpu::with_options(DeviceOptions::default()) else { return };
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let g = place();
        let surface = Surface::of(&g, &[[0.0, 2.5, -2.0]]);
        let kernels = Arc::new(Kernels::new(&device));
        let [mut whole, mut soon] = [(); 2].map(|_| {
            let mut viewer = Gpu::renderer(device.clone(), queue.clone());
            viewer.upload(&g);
            let relit = Relit::new(&device, &queue, kernels.clone(), &viewer, &surface).expect("lights");
            (viewer, relit)
        });
        let colors = |v: &mut Gpu| v.download_params().unwrap().colors;
        let lamp = |id: u32, at: [f32; 3]| Lamp { id, at, reach: 6.0, ..Default::default() };
        let mut lights = Lights { own: 0.7, lamps: vec![lamp(1, [0.1, 2.0, 0.2]), lamp(2, [-1.0, 1.8, 0.5]), lamp(3, [1.0, 1.9, -0.6])] };
        whole.1.set(&lights);
        soon.1.set_soon(&lights);
        let at_once = colors(&mut soon.0);
        assert!(soon.1.behind() && at_once != g.colors && at_once != colors(&mut whole.0), "lit, its shadows to come");
        for left in [true, true, false] {
            soon.1.go_on();
            assert_eq!(soon.1.behind(), left, "a lamp at a time");
        }
        assert_eq!(colors(&mut soon.0), colors(&mut whole.0));
        // Dragged: that one looks around itself with the change. One taken away: the others need not.
        lights.lamps[1].at[0] += 0.1;
        soon.1.set_soon(&lights);
        assert!(!soon.1.behind(), "one moved a little");
        lights.lamps.remove(0);
        soon.1.set_soon(&lights);
        assert!(!soon.1.behind(), "one taken away");
        whole.1.set(&lights);
        assert_eq!(colors(&mut soon.0), colors(&mut whole.0));
    }

    /// A lamp shows over the view where it is, with its flare across the picture; a thing before it hides both.
    #[test]
    fn a_lamp_shows_with_its_flare_and_hides_behind_a_thing() {
        let Ok(gpu) = Gpu::with_options(DeviceOptions::default()) else { return };
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let g = place();
        let surface = Surface::of(&g, &[[0.0, 2.5, -2.0]]);
        let mut viewer = Gpu::renderer(device.clone(), queue.clone());
        viewer.upload(&g);
        let mut relit = Relit::new(&device, &queue, Arc::new(Kernels::new(&device)), &viewer, &surface).expect("lights");
        let (w, h) = (256u32, 144u32);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TARGET,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target = texture.create_view(&Default::default());
        let mut shot = |relit: &Relit, eye: [f32; 3], ahead: [f32; 3]| -> Vec<u8> {
            let camera = Camera::look(eye, ahead, [0.0, 1.0, 0.0], 1.0, w, h);
            viewer.step(&camera, [0.0; 3], Target::None, None).unwrap();
            viewer.present(&target);
            relit.draw(&camera, &target);
            let row = (w * 4).next_multiple_of(256);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(row * h), usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            let mut enc = device.create_command_encoder(&Default::default());
            enc.copy_texture_to_buffer(
                texture.as_image_copy(),
                wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            queue.submit([enc.finish()]);
            buffer.map_async(wgpu::MapMode::Read, .., |r| r.unwrap());
            crate::gpu::wait_for_gpu(&device, "a test's picture").unwrap(); // i18n: not shown
            let bytes = buffer.get_mapped_range(..).unwrap();
            (0..h as usize).flat_map(|y| bytes[y * row as usize..][..w as usize * 4].to_vec()).collect()
        };
        let pixel = |p: &[u8], x: u32, y: u32| -> [u8; 3] { let i = ((y * w + x) * 4) as usize; [p[i], p[i + 1], p[i + 2]] };
        let lamp = Lamp { id: 1, at: [0.0, 1.5, 0.0], color: [255, 160, 80], flare: 0.0, ..Default::default() };
        let front = ([0.0, 1.5, -2.0], [0.0, 0.0, 1.0]);
        relit.set(&Lights { lamps: vec![lamp.clone()], ..Default::default() });
        let plain = shot(&relit, front.0, front.1);
        let middle = pixel(&plain, w / 2, h / 2);
        assert!(middle[0] > 230 && middle[1] > 200, "the lamp itself: {middle:?}");
        relit.set(&Lights { lamps: vec![Lamp { flare: 0.8, ..lamp.clone() }], ..Default::default() });
        let flared = shot(&relit, front.0, front.1);
        let sum = |p: &[u8]| p.iter().map(|v| u64::from(*v)).sum::<u64>();
        assert!(sum(&flared) > sum(&plain) * 102 / 100, "{} {}", sum(&flared), sum(&plain));
        // From under the plate, the lamp over its middle is hidden, flare and all.
        let below = ([0.0, 0.3, 0.0], [0.0, 1.0, 0.02]);
        let hidden = shot(&relit, below.0, below.1);
        relit.set(&Lights { lamps: vec![Lamp { flare: 0.0, ..lamp.clone() }], ..Default::default() });
        let hidden_plain = shot(&relit, below.0, below.1);
        assert!(sum(&hidden).abs_diff(sum(&hidden_plain)) * 200 < sum(&hidden_plain).max(200), "{} {}", sum(&hidden), sum(&hidden_plain));
    }
}
