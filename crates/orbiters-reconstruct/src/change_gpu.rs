//! One set of splats becoming another where it is shown, on the GPU (shaders/change.wgsl): a wave of light runs outward from a point, the new
//! place behind it, the old one before it. Both are in one uploaded set, the old one's splats first, so nothing is loaded while it runs; a
//! frame of it costs one small pass over the splats and one over the sky map.
//!
//! It writes into the renderer's own buffers, as crate::lights_gpu does: what each splat is, is put by first (24 bytes a splat).

use crate::gaussians::PACKED;
use crate::gpu::Gpu;
use bytemuck::{Pod, Zeroable};
use std::sync::Arc;
use wgpu::util::DeviceExt as _;

/// How a wave is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wave {
    /// Where it starts, in the splats' own space.
    pub center: [f32; 3],
    /// How far it has run, and its band's width (metres).
    pub front: f32,
    pub band: f32,
    /// How far up what stands goes in the band (metres), and how strong its light is (0 to 1).
    pub lift: f32,
    pub glow: f32,
    pub light: [f32; 3],
    /// How far the new sky has come from the horizon (0 to 1).
    pub sky: f32,
}

impl Wave {
    /// The wave at `t` (0: not begun, 1: over) of a set whose farthest splat is `farthest` from `center`: slow at the feet, where it is seen as
    /// a ring on the floor, and faster and wider as it goes.
    pub fn at(t: f32, center: [f32; 3], farthest: f32, light: [f32; 3]) -> Self {
        /// How much faster it is at its end than at its start: e to this.
        const GROWS: f32 = 3.2;
        let t = t.clamp(0.0, 1.0);
        let run = ((t * GROWS).exp() - 1.0) / (GROWS.exp() - 1.0);
        let band = |front: f32| 0.7 + 0.45 * front;
        // At the end the whole band is past the farthest.
        let whole = (farthest.max(1.0) + 0.75) / (1.0 - 0.46);
        let front = run * whole;
        // The ring forms at the start and is gone at the end, never at once.
        let edge = (t / 0.06).min((1.0 - t) / 0.08).clamp(0.0, 1.0);
        Self { center, front, band: band(front), lift: 0.07 * edge, glow: 0.85 * edge, light, sky: ((t - 0.2) / 0.75).clamp(0.0, 1.0) }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct Uniform {
    center: [f32; 3],
    front: f32,
    light: [f32; 3],
    band: f32,
    lift: f32,
    glow: f32,
    split: u32,
    splats: u32,
    sky_width: u32,
    sky: f32,
    pad: [f32; 2],
}

/// The pipelines, made once for a device.
pub struct Kernels {
    keep: wgpu::ComputePipeline,
    splats: wgpu::ComputePipeline,
    sky: wgpu::ComputePipeline,
}

impl Kernels {
    pub fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("change"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders/change.wgsl").into()) });
        let entry = |binding: u32, ty: wgpu::BufferBindingType| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let (read, write) = (wgpu::BufferBindingType::Storage { read_only: true }, wgpu::BufferBindingType::Storage { read_only: false });
        let group = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("change"),
            entries: &[entry(0, wgpu::BufferBindingType::Uniform), entry(1, write), entry(2, write), entry(3, read), entry(4, write)],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("change"), bind_group_layouts: &[Some(&group)], immediate_size: 0 });
        let compute = |name: &str| device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(name), layout: Some(&layout), module: &module, entry_point: Some(name), compilation_options: Default::default(), cache: None });
        Self { keep: compute("keep"), splats: compute("change_splats"), sky: compute("change_sky") }
    }
}

/// Workgroups of 256 for `n`, over two dimensions past what one takes.
fn groups(n: usize) -> (u32, u32) {
    let g = n.div_ceil(256).max(1) as u32;
    if g <= 65_535 { (g, 1) } else { (65_535, g.div_ceil(65_535)) }
}

/// A change of the splats a renderer holds.
pub struct Changing {
    queue: wgpu::Queue,
    device: wgpu::Device,
    kernels: Arc<Kernels>,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    splats: usize,
    split: usize,
    sky_width: u32,
    now: Option<Wave>,
}

impl Changing {
    /// Of the splats uploaded to `gpu`, whose first `split` go and whose others come, and of its sky map, which goes from `skies.0` to
    /// `skies.1` (as wide as the one set; none: the sky stays as it is).
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, kernels: Arc<Kernels>, gpu: &Gpu, split: usize, skies: Option<(&[[f32; 3]], &[[f32; 3]])>) -> Option<Self> {
        let (params, splats) = gpu.splats_buffer()?;
        if splats == 0 || split > splats || params.size() < (splats * PACKED * 4) as u64 {
            return None;
        }
        let buffer = |label: &str, size: usize, usage: wgpu::BufferUsages| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: size as u64, usage, mapped_at_creation: false });
        let uniform = buffer("change", std::mem::size_of::<Uniform>(), wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        let kept = buffer("splats put by", splats * 24, wgpu::BufferUsages::STORAGE); // i18n: not shown
        let none = buffer("no sky", 16, wgpu::BufferUsages::STORAGE); // i18n: not shown
        let map = gpu.sky_buffer().zip(skies).filter(|((_, width), (from, to))| {
            let texels = (*width as usize) * (*width as usize / 2);
            from.len() == texels && to.len() == texels
        });
        let packed = |sky: &[[f32; 3]]| -> Vec<u32> { sky.iter().map(|c| u32::from_le_bytes([c[0], c[1], c[2], 0.0].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8))).collect() };
        let texels: Vec<u32> = map.map_or_else(|| vec![0; 4], |(_, (from, to))| [packed(from), packed(to)].concat());
        let texels = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("skies"), contents: bytemuck::cast_slice(&texels), usage: wgpu::BufferUsages::STORAGE });
        let (sky, sky_width) = map.map_or((&none, 0), |((sky, width), _)| (sky, width));
        let entries: Vec<_> = [&uniform, params, &kept, &texels, sky].iter().enumerate().map(|(i, b)| wgpu::BindGroupEntry { binding: i as u32, resource: b.as_entire_binding() }).collect();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("change"), layout: &kernels.keep.get_bind_group_layout(0), entries: &entries });
        let mut out = Self { queue: queue.clone(), device: device.clone(), kernels, uniform, group, splats, split, sky_width, now: None };
        out.run(&Uniform { splats: splats as u32, ..Default::default() }, true);
        Some(out)
    }

    /// The splats and the sky as `wave` has them. Asked again with the same one, nothing is done.
    pub fn set(&mut self, wave: &Wave) {
        if self.now == Some(*wave) {
            return;
        }
        self.now = Some(*wave);
        let Wave { center, front, band, lift, glow, light, sky } = *wave;
        self.run(&Uniform { center, front, light, band, lift, glow, split: self.split as u32, splats: self.splats as u32, sky_width: self.sky_width, sky, pad: [0.0; 2] }, false);
    }

    fn run(&mut self, uniform: &Uniform, keep: bool) {
        self.queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(uniform));
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &self.group, &[]);
            pass.set_pipeline(if keep { &self.kernels.keep } else { &self.kernels.splats });
            let (x, y) = groups(self.splats);
            pass.dispatch_workgroups(x, y, 1);
            if !keep && self.sky_width > 0 {
                pass.set_pipeline(&self.kernels.sky);
                let (x, y) = groups((self.sky_width * self.sky_width / 2) as usize);
                pass.dispatch_workgroups(x, y, 1);
            }
        }
        self.queue.submit([enc.finish()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gaussians::{sigmoid, Gaussians};

    #[test]
    fn a_wave_starts_at_the_feet_passes_everything_and_never_goes_back() {
        for farthest in [3.0, 40.0, 400.0] {
            let at = |t: f32| Wave::at(t, [0.0; 3], farthest, [1.0; 3]);
            assert_eq!((at(0.0).front, at(0.0).glow, at(0.0).sky), (0.0, 0.0, 0.0));
            let end = at(1.0);
            // The latest splat's number of its own is 0.35, and it is through at 0.65 more.
            assert!((end.front - farthest) / end.band >= 1.0, "{farthest}: {end:?}");
            assert_eq!((end.glow, end.lift, end.sky), (0.0, 0.0, 1.0));
            let mut last = -1.0;
            for i in 0..=100 {
                let front = at(i as f32 / 100.0).front;
                assert!(front > last);
                last = front;
            }
            assert!(at(0.2).front < end.front * 0.06, "slow at the feet: {}", at(0.2).front);
        }
    }

    /// On the GPU: before the wave the old set alone, as it was to the bit that is kept; behind it the new one alone; low splats never move.
    #[test]
    fn the_old_set_gives_way_to_the_new_one_and_the_floor_stays() {
        let Ok(mut gpu) = Gpu::new() else { return };
        let mut g = Gaussians::default();
        for i in 0..200 {
            let a = i as f32 * 0.5;
            // The first hundred go, the others come; every other one lies on the floor.
            g.push([(a.sin()) * (1.0 + a % 9.0), if i % 2 == 0 { 0.0 } else { 1.5 }, a.cos() * (1.0 + a % 9.0)], [-3.0, -3.5, -4.0], [1.0, 0.0, 0.0, 0.0], 2.0, [0.2, 0.4, 0.6]);
        }
        gpu.upload(&g);
        let (old_sky, new_sky) = (vec![[0.2; 3]; 32], vec![[0.8; 3]; 32]);
        gpu.set_sky(Some((8, &old_sky))).unwrap();
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let mut change = Changing::new(&device, &queue, Arc::new(Kernels::new(&device)), &gpu, 100, Some((&old_sky, &new_sky))).unwrap();
        let mut read = |t: f32| {
            change.set(&Wave::at(t, [0.0; 3], 12.0, [1.0; 3]));
            (gpu.download_params().unwrap(), gpu.sky().unwrap().unwrap().1)
        };
        let shown = |g: &Gaussians, i: usize| sigmoid(g.opacity_logits[i]);
        for (t, there, sky) in [(0.0, 0..100, 0.2), (1.0, 100..200, 0.8)] {
            let (now, texels) = read(t);
            for i in 0..200 {
                assert_eq!(shown(&now, i) > 0.5, there.contains(&i), "splat {i} at {t}");
                assert_eq!(now.means[i], g.means[i]);
                if there.contains(&i) {
                    assert!((now.log_scales[i][1] + 3.5).abs() < 0.01 && (now.colors[i][2] - 0.6).abs() < 0.01 && (shown(&now, i) - sigmoid(2.0)).abs() < 0.01);
                }
            }
            assert!(texels.iter().all(|c| (c[0] - sky).abs() < 0.01), "the sky at {t}");
        }
        let mut lifted = 0;
        for step in 1..20 {
            let (now, _) = read(step as f32 / 20.0);
            for i in 0..200 {
                assert_eq!([now.means[i][0], now.means[i][2]], [g.means[i][0], g.means[i][2]], "never sideways");
                let up = now.means[i][1] - g.means[i][1];
                assert!((0.0..=0.071).contains(&up));
                lifted += usize::from(up > 0.01);
                assert!(i % 2 == 1 || up == 0.0, "the floor stays");
            }
        }
        assert!(lifted > 0);
    }

    /// The programs are made on this computer's graphics card and the picture is drawn, from the first moment to the last: a red wall gives way to a green
    /// one, and no pixel is ever no number. (A reserved word in the shader was found by the finished program alone: batch 1308.)
    #[test]
    fn a_picture_is_drawn_all_through_the_change() {
        let Ok(mut gpu) = Gpu::new() else { return };
        let mut g = Gaussians::default();
        for color in [[0.9, 0.1, 0.1], [0.1, 0.9, 0.1]] {
            for x in -14..=14 {
                for y in 0..=28 {
                    g.push([x as f32 * 0.1, y as f32 * 0.1, 3.0], [(0.09f32).ln(); 3], [1.0, 0.0, 0.0, 0.0], 5.0, color);
                }
            }
        }
        let split = g.len() / 2;
        gpu.upload(&g);
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let mut change = Changing::new(&device, &queue, Arc::new(Kernels::new(&device)), &gpu, split, None).unwrap();
        let camera = crate::camera::Camera::look([0.0, 1.4, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 0.6, 64, 48);
        let middles: Vec<[f32; 4]> = (0..=20)
            .map(|step| {
                change.set(&Wave::at(step as f32 / 20.0, [0.0; 3], 4.0, [1.0; 3]));
                let picture = crate::train::render(&mut gpu, &camera, [0.0; 3]).expect("a picture");
                assert!(picture.iter().flatten().all(|v| v.is_finite()), "step {step}");
                picture[24 * 64 + 32]
            })
            .collect();
        let (first, last) = (middles[0], middles[20]);
        assert!(first[0] > 0.7 && first[1] < 0.3, "the old place at the start: {first:?}");
        assert!(last[1] > 0.7 && last[0] < 0.3, "the new one at the end: {last:?}");
        assert!(middles.iter().any(|m| m[2] > 0.3), "the wave's light passes: {middles:?}");
    }
}
