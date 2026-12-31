//! One set of splats becoming another where it is shown, on the GPU (shaders/change.wgsl): a wave of light runs outward from a point, the new
//! place behind it, the old one before it. Both are in one uploaded set, the old one's splats first, so nothing is loaded while it runs; a
//! frame of it costs one small pass over the splats and one over the sky map.
//!
//! It writes into the renderer's own buffers, as crate::lights_gpu does: what each splat is, is put by first (24 bytes a splat).

use crate::gaussians::{Gaussians, PACKED};
use crate::gpu::Gpu;
use bytemuck::{Pod, Zeroable};
use std::sync::Arc;
use wgpu::util::DeviceExt as _;

/// The logarithm the wave runs in: of how many metres from the feet, a metre added so that it begins at 0 there.
fn far_of(metres: f32) -> f32 {
    (1.0 + metres.max(0.0)).ln()
}

/// How far from the feet a splat counts as: along the floor first, a height for less than a distance (shaders/change.wgsl has the same).
fn from_feet(at: [f32; 3], center: [f32; 3]) -> f32 {
    let d = [at[0] - center[0], (at[1] - center[1]) * 0.7, at[2] - center[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// The wave's band, in the logarithm: it starts at a third of the distance it reaches to and so is wider the further it is, and every place takes as long
/// as every other to change.
const BAND: f32 = 1.2;
/// The nearest and the farthest the wave's end is (metres). What is further is drawn as the end is: a picture's outermost splats lie kilometres off.
const END_M: [f32; 2] = [3.0, 400.0];
/// How much of its time the front goes evenly in the logarithm of the distance; the rest goes where there is something to see.
const EVEN: f32 = 0.4;
const STEPS: usize = 64;

/// When the wave is where, for two pictures: it spends its time where the eye sees it. Even steps in metres have everything within twenty metres change in
/// one frame and nothing after it (batch 1308, seen on film).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    center: [f32; 3],
    /// How far the front is after so many of [`STEPS`] of its time, in the logarithm: from 0 until the whole band is past the end.
    front: [f32; STEPS + 1],
    end: f32,
}

impl Pace {
    /// From `center` on the ground, for `sets` (what goes, what comes) as eyes `eye` metres over it see them.
    pub fn of(center: [f32; 3], eye: f32, sets: [(&Gaussians, std::ops::Range<usize>); 2]) -> Self {
        /// Bins over the logarithm to [`END_M`], and the directions seen apart (around, and up and down).
        const BINS: usize = 96;
        const AROUND: usize = 36;
        const UP: usize = 18;
        let most = far_of(END_M[1]);
        let bin = |far: f32| ((far / most * BINS as f32) as usize).min(BINS - 1);
        let from = [center[0], center[1] + eye, center[2]];
        let cell_size = 4.0 * std::f32::consts::PI / (AROUND * UP) as f32;
        let (mut seen, mut count) = ([0.0f32; BINS], [0usize; BINS]);
        for (g, range) in sets {
            // How much of each direction the splats of each distance cover.
            let mut cover = vec![0.0f32; BINS * AROUND * UP];
            for i in range {
                let (at, scale) = (g.means[i], g.log_scales[i]);
                if !at.iter().chain(&scale).all(|v| v.is_finite()) {
                    continue;
                }
                let to = [at[0] - from[0], at[1] - from[1], at[2] - from[2]];
                let away2 = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).max(0.01);
                let mut s = scale;
                s.sort_by(f32::total_cmp);
                let b = bin(far_of(from_feet(at, center)));
                count[b] += 1;
                // (Its two longer sides, as its face turns: about what is seen of it. One across the whole view counts as one direction.)
                let covers = (std::f32::consts::PI * (s[1] + s[2]).exp() * crate::gaussians::sigmoid(g.opacity_logits[i]) / away2).min(cell_size);
                let around = ((to[0].atan2(to[2]) / std::f32::consts::TAU + 0.5) * AROUND as f32) as usize % AROUND;
                // (Even in the sine, so that every direction is as large as every other.)
                let up = (((to[1] / away2.sqrt()).clamp(-1.0, 1.0) + 1.0) * 0.5 * UP as f32) as usize;
                cover[(around * UP + up.min(UP - 1)) * BINS + b] += covers / cell_size;
            }
            // Nearest first: what is behind something is not seen.
            for cell in cover.chunks_exact(BINS) {
                let mut through = 1.0;
                for (b, c) in cell.iter().enumerate() {
                    let here = through * (1.0 - (-c).exp());
                    seen[b] += here;
                    through -= here;
                }
            }
        }
        // Its end: past nearly every splat. What little is further goes with the end.
        let all: usize = count.iter().sum();
        let mut past = 0;
        let last = count.iter().position(|n| {
            past += n;
            past as f32 >= all as f32 * 0.98
        });
        let end = ((last.unwrap_or(0) + 1) as f32 / BINS as f32 * most).clamp(far_of(END_M[0]), most);
        let bins = ((end / most * BINS as f32).ceil() as usize).clamp(1, BINS);
        // (What is further goes with the end.)
        let beyond: f32 = seen[bins..].iter().sum();
        seen[bins - 1] += beyond;
        // What changes as the front goes on is what its band is over, most in its middle: not only what its edge has just come to. A front that hurried
        // over an empty stretch by its edge alone took all that stood in the band with it (a step of 23 % outdoors).
        let wide = most / BINS as f32;
        let rows = ((end + BAND) / wide).ceil() as usize;
        let changes: Vec<f32> = (0..rows)
            .map(|f| {
                let front = (f as f32 + 0.5) * wide;
                seen[..bins].iter().enumerate().map(|(b, s)| s * (1.0 - ((front - (b as f32 + 0.5) * wide) / BAND - 0.5).abs() / 0.5).max(0.0)).sum()
            })
            .collect();
        let whole: f32 = changes.iter().sum();
        // How much of its time is gone when it is through each of these; then the other way round.
        let mut gone = vec![0.0f32; rows + 1];
        let mut sum = 0.0;
        for (f, change) in changes.iter().enumerate() {
            sum += change;
            let even = (f + 1) as f32 / rows as f32;
            gone[f + 1] = if whole > 0.0 { EVEN * even + (1.0 - EVEN) * sum / whole } else { even };
        }
        let front = std::array::from_fn(|k| {
            let t = k as f32 / STEPS as f32;
            let f = gone.partition_point(|g| *g < t).clamp(1, rows);
            let part = ((t - gone[f - 1]) / (gone[f] - gone[f - 1]).max(1e-6)).clamp(0.0, 1.0);
            if k == STEPS { end + BAND } else { (f as f32 - 1.0 + part) / rows as f32 * (end + BAND) }
        });
        Self { center, front, end }
    }

    fn at(&self, t: f32) -> f32 {
        let at = t.clamp(0.0, 1.0) * STEPS as f32;
        let i = (at as usize).min(STEPS - 1);
        self.front[i] + (self.front[i + 1] - self.front[i]) * (at - i as f32)
    }
}

/// How a wave is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wave {
    /// Where it starts, in the splats' own space.
    pub center: [f32; 3],
    /// How far its front edge has come, its band's width behind it and its end, all in the logarithm of the distance.
    pub front: f32,
    pub band: f32,
    pub end: f32,
    /// How far up what stands goes in the band (metres), and how strong its light is (0 to 1).
    pub lift: f32,
    pub glow: f32,
    pub light: [f32; 3],
    /// How far the new sky has come from the horizon (0 to 1).
    pub sky: f32,
}

impl Wave {
    /// The wave at `t` (0: not begun, 1: over): from the feet at once, on at `pace`.
    pub fn at(t: f32, pace: &Pace, light: [f32; 3]) -> Self {
        let t = t.clamp(0.0, 1.0);
        // (A little ahead from the start, so that it is seen to begin at once.)
        let front = pace.at(t) + BAND * 0.3 * (t / 0.05).min(1.0) * (1.0 - t);
        // Its light comes at the start and is gone at the end, never at once.
        let edge = (t / 0.04).min((1.0 - t) / 0.08).clamp(0.0, 1.0);
        // The sky is behind everything: it follows from where the front has left what is near.
        Self { center: pace.center, front, band: BAND, end: pace.end, lift: 0.07 * edge, glow: 0.8 * edge, light, sky: ((t - 0.35) / 0.65).clamp(0.0, 1.0) }
    }

    /// How far off it is brightest (metres).
    pub fn bright_at(&self) -> f32 {
        (self.front - self.band * 0.5).max(0.0).exp() - 1.0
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
    end: f32,
    pad: f32,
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
        let Wave { center, front, band, end, lift, glow, light, sky } = *wave;
        self.run(&Uniform { center, front, light, band, lift, glow, split: self.split as u32, splats: self.splats as u32, sky_width: self.sky_width, sky, end, pad: 0.0 }, false);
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
    use crate::gaussians::sigmoid;

    /// Two made-up places in one set and where the second begins: every spot `(at, size)` in the first one's colours, then in the second's, about as
    /// different as two dim places are.
    fn two_places(spots: &[([f32; 3], f32)]) -> (Gaussians, usize) {
        let mut g = Gaussians::default();
        for color in [[0.32, 0.30, 0.26], [0.14, 0.24, 0.36]] {
            for (i, (at, size)) in spots.iter().enumerate() {
                let own = 0.6 + 0.8 * ((i as f32 * 0.618).fract());
                g.push(*at, [size.ln(); 3], [1.0, 0.0, 0.0, 0.0], 4.0, color.map(|c| c * own));
            }
        }
        let split = spots.len();
        (g, split)
    }

    /// A room of five metres by twelve, 2.8 m high.
    fn room() -> Vec<([f32; 3], f32)> {
        let mut spots = Vec::new();
        let line = |half: f32| (0..=(half * 8.0) as i32).map(move |i| i as f32 * 0.25 - half);
        for z in line(6.0) {
            for x in line(2.5) {
                spots.extend([([x, 0.0, z], 0.16), ([x, 2.8, z], 0.16)]);
            }
            for y in line(1.4) {
                spots.extend([([-2.5, y + 1.4, z], 0.16), ([2.5, y + 1.4, z], 0.16)]);
            }
        }
        for x in line(2.5) {
            for y in line(1.4) {
                spots.extend([([x, y + 1.4, -6.0], 0.16), ([x, y + 1.4, 6.0], 0.16)]);
            }
        }
        spots
    }

    /// Open ground with trees from six metres to sixty, mountains at 300 m, and a handful of splats kilometres off, as downloaded pictures have.
    fn outdoors() -> Vec<([f32; 3], f32)> {
        let mut spots = Vec::new();
        let turn = |i: usize, of: usize| (i as f32 / of as f32 * std::f32::consts::TAU).sin_cos();
        for ring in 0..90 {
            let r = 0.4 * (ring as f32 * 0.0745).exp();
            for i in 0..100 {
                let (s, c) = turn(i, 100);
                spots.push(([s * r, 0.0, c * r], r * 0.05));
            }
        }
        for tree in 0..60 {
            let r = 6.0 * 10f32.powf((tree as f32 * 0.618).fract());
            let (s, c) = ((tree as f32) * 2.399).sin_cos();
            let tall = 4.0 + 5.0 * (tree as f32 * 0.37).fract();
            for i in 0..60 {
                let up = i as f32 / 60.0;
                let wide = (1.0 - up) * 1.1 * ((i * 7 % 11) as f32 / 5.0 - 1.0);
                spots.push(([s * r + c * wide, 0.3 + up * tall, c * r - s * wide], 0.28));
            }
        }
        for i in 0..260 {
            let (s, c) = turn(i, 260);
            for up in 0..7 {
                spots.push(([s * 300.0, up as f32 * 7.0, c * 300.0], 5.0));
            }
        }
        for i in 0..20 {
            let (s, c) = turn(i, 20);
            spots.push(([s * 6000.0, 900.0, c * 6000.0], 20.0));
        }
        spots
    }

    fn pace(g: &Gaussians, split: usize) -> Pace {
        Pace::of([0.0; 3], 1.6, [(g, 0..split), (g, split..g.len())])
    }

    /// For the tests that look at splats near the feet alone.
    fn near(g: &Gaussians) -> Pace {
        pace(g, g.len() / 2)
    }

    #[test]
    fn a_wave_starts_at_the_feet_passes_everything_and_never_goes_back() {
        for (spots, farthest) in [(room(), 6.6), (outdoors(), 300.0)] {
            let (g, split) = two_places(&spots);
            let pace = pace(&g, split);
            let at = |t: f32| Wave::at(t, &pace, [1.0; 3]);
            assert_eq!((at(0.0).front, at(0.0).glow, at(0.0).sky), (0.0, 0.0, 0.0));
            let end = at(1.0);
            let end_m = end.end.exp() - 1.0;
            assert!((farthest * 0.9..farthest * 1.2).contains(&end_m), "the few that lie kilometres off do not say where it ends: {end_m}");
            // The latest splat's number of its own is 0.35, and it is through at 0.65 more.
            assert!((end.front - end.end) / end.band >= 0.9999, "{end:?}");
            assert_eq!((end.glow, end.lift, end.sky), (0.0, 0.0, 1.0));
            let mut last = -1.0;
            for i in 0..=100 {
                let front = at(i as f32 / 100.0).front;
                assert!(front > last);
                last = front;
            }
            assert!(at(0.08).front > 0.4, "it is seen to start at once: {}", at(0.08).front);
        }
        // In the open: about where the owner's film showed that it has to be.
        let (g, split) = two_places(&outdoors());
        let pace = pace(&g, split);
        let bright = [0.25, 0.5, 0.9].map(|t| Wave::at(t, &pace, [1.0; 3]).bright_at());
        assert!((0.8..6.0).contains(&bright[0]) && (4.0..25.0).contains(&bright[1]) && bright[2] > 80.0, "{bright:?}");
    }

    /// The owner's film of the first one: everything within twenty metres changed in one frame, then nothing for two seconds. Over three seconds at 30 a second
    /// no step changes what is drawn by more than 12 % of the whole difference, its light counted, and it is under way all the time.
    #[test]
    fn no_step_of_the_change_is_a_cut_and_none_of_it_is_empty() {
        const FRAMES: usize = 90;
        let Ok(mut gpu) = Gpu::new() else { return };
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let kernels = Arc::new(Kernels::new(&device));
        for (name, spots) in [("room", room()), ("outdoors", outdoors())] {
            let (g, split) = two_places(&spots);
            let pace = pace(&g, split);
            gpu.upload(&g);
            let mut change = Changing::new(&device, &queue, kernels.clone(), &gpu, split, None).unwrap();
            let camera = crate::camera::Camera::look([0.0, 1.6, 0.0], [0.0, -0.1, 1.0], [0.0, 1.0, 0.0], 1.5, 80, 60);
            let pictures: Vec<Vec<[f32; 4]>> = (0..=FRAMES)
                .map(|i| {
                    change.set(&Wave::at(i as f32 / FRAMES as f32, &pace, [0.8, 0.9, 1.0]));
                    crate::train::render(&mut gpu, &camera, [0.02, 0.03, 0.05]).expect("a picture")
                })
                .collect();
            let apart = |a: &[[f32; 4]], b: &[[f32; 4]]| a.iter().zip(b).map(|(a, b)| (0..3).map(|c| (a[c] - b[c]).abs()).sum::<f32>()).sum::<f32>();
            let whole = apart(&pictures[0], &pictures[FRAMES]);
            let steps: Vec<f32> = pictures.windows(2).map(|p| apart(&p[0], &p[1]) / whole).collect();
            let (at, most) = steps.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            assert!(most <= 0.12, "{name}: {most} at step {at}; {steps:?}");
            // (The first two tenths are at the feet and beside them, under what a person looking ahead sees.)
            for part in 2..8 {
                let moved: f32 = steps[part * FRAMES / 10..(part + 1) * FRAMES / 10].iter().sum();
                assert!(moved > 0.02, "{name}: nothing in tenth {part}; {steps:?}");
            }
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
        let pace = near(&g);
        let mut read = |t: f32| {
            change.set(&Wave::at(t, &pace, [1.0; 3]));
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
        let pace = near(&g);
        let camera = crate::camera::Camera::look([0.0, 1.4, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 0.6, 64, 48);
        let middles: Vec<[f32; 4]> = (0..=20)
            .map(|step| {
                change.set(&Wave::at(step as f32 / 20.0, &pace, [1.0; 3]));
                let picture = crate::train::render(&mut gpu, &camera, [0.0; 3]).expect("a picture");
                assert!(picture.iter().flatten().all(|v| v.is_finite()), "step {step}");
                picture[24 * 64 + 32]
            })
            .collect();
        let (first, last) = (middles[0], middles[20]);
        assert!(first[0] > 0.7 && first[1] < 0.3, "the old place at the start: {first:?}");
        assert!(last[1] > 0.7 && last[0] < 0.3, "the new one at the end: {last:?}");
        assert!(middles.iter().any(|m| m[2] > 0.2), "the wave's light passes: {middles:?}");
    }
}
