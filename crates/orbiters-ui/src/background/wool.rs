//! Wool Stitches: knitted wool seen through a macro lens, drifting slowly (batch 1232 B1). The mathematics of React Bits'
//! knitted-fabric background (Copyright (c) 2026 David Haz, MIT + Commons Clause, `assets/licenses/react-bits.txt`), ported
//! inside this application with its default look; nothing follows the pointer (no focus under it, no press).
//!
//! Passes, as the reference: the stitches (colour, height, normal, fibre), the light (shadows, enclosure, sheen, fuzz, and
//! the circle of confusion), the lens, five levels of bloom down and four back up, and the finish.

use super::{bind, pass, rgb, target, uniforms, view, Bound, Made, HALO, ONCE, OUT};
use crate::background::{Backdrop, Time};
use egui_wgpu::wgpu;

/// The reference's defaults (its component's props).
mod look {
    pub const STITCH: f32 = 22.0;
    pub const TILT: f32 = 32.0;
    pub const BLUR: f32 = 0.6;
    pub const LIGHT_ANGLE: f32 = 125.0;
    pub const SHEEN: f32 = 0.6;
    pub const FUZZ: f32 = 0.6;
    pub const FOLDS: f32 = 0.6;
    pub const GRAIN: f32 = 0.05;
    pub const BLOOM: f32 = 0.35;
    pub const SPEED: f64 = 0.5;
    /// Seconds the stitches take to tighten in.
    pub const INTRO: f64 = 2.6;
    /// Its field of view, degrees.
    pub const FOV: f32 = 34.0;
}

/// Bloom levels.
const LEVELS: usize = 5;

/// What the reference's still frame stands at: past its intro, as it shows itself.
const STILL_AT: f64 = 8.0;

pub(super) const SOURCES: [(&str, &str); 5] = [
    ("wool-gbuffer", include_str!("wool_gbuffer.wgsl")),
    ("wool-light", include_str!("wool_light.wgsl")),
    ("wool-dof", include_str!("wool_dof.wgsl")),
    ("wool-bloom", include_str!("wool_bloom.wgsl")),
    ("wool-finish", include_str!("wool_finish.wgsl")),
];

/// A shader by its pipeline's name, whole.
pub(super) fn source(name: &str) -> String {
    let common = include_str!("wool_common.wgsl");
    let full = include_str!("full.wgsl");
    let own = SOURCES.iter().find(|(n, _)| *n == name).map_or("", |(_, s)| s);
    if name == "wool-bloom" {
        [full, own].concat()
    } else {
        [full, common, own].concat()
    }
}

/// Every shader, as compiled (tests).
#[cfg(test)]
pub(super) fn sources() -> Vec<(&'static str, String)> {
    SOURCES.iter().map(|(n, _)| (*n, source(n))).collect()
}

fn plain(format: wgpu::TextureFormat) -> Option<wgpu::ColorTargetState> {
    Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })
}

/// Its pipelines.
pub(super) fn make(device: &wgpu::Device, made: &mut std::collections::HashMap<&'static str, wgpu::RenderPipeline>) {
    let one = |name: &'static str, entry: &str, targets: &[Option<wgpu::ColorTargetState>]| {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
            source: wgpu::ShaderSource::Wgsl(source(name).into()),
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
            layout: None,
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_full"), buffers: &[], compilation_options: Default::default() },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(entry), targets, compilation_options: Default::default() }),
            multiview_mask: None,
            cache: None,
        })
    };
    let add = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
    made.insert("wool-gbuffer", one("wool-gbuffer", "fs_main", &[plain(OUT), plain(OUT)]));
    made.insert("wool-light", one("wool-light", "fs_main", &[plain(HALO)]));
    made.insert("wool-dof", one("wool-dof", "fs_main", &[plain(HALO)]));
    made.insert("wool-down", one("wool-bloom", "fs_down", &[plain(HALO)]));
    made.insert(
        "wool-up",
        one("wool-bloom", "fs_up", &[Some(wgpu::ColorTargetState { format: HALO, blend: Some(wgpu::BlendState { color: add, alpha: add }), write_mask: wgpu::ColorWrites::ALL })]),
    );
    made.insert("wool-finish", one("wool-finish", "fs_main", &[plain(OUT)]));
}

struct Level {
    view: wgpu::TextureView,
    /// Reads the level above (down), and this level into the one above (up; none for the first).
    down: wgpu::BindGroup,
    up: Option<wgpu::BindGroup>,
}

pub(super) struct Wool {
    params: wgpu::Buffer,
    a: wgpu::TextureView,
    b: wgpu::TextureView,
    lit: wgpu::TextureView,
    lens: wgpu::TextureView,
    levels: Vec<Level>,
    gbuffer_group: wgpu::BindGroup,
    light_group: wgpu::BindGroup,
    dof_group: wgpu::BindGroup,
    finish_group: wgpu::BindGroup,
    size: [f32; 2],
    css: [f32; 2],
}

/// sRGB to linear, as the reference reads its colours.
fn linear(c: [f32; 3]) -> [f32; 3] {
    c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) })
}

impl Wool {
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue, pipelines: &Made, sampler: &wgpu::Sampler, css: [f32; 2], size: [u32; 2]) -> Self {
        let params = uniforms(device, 32);
        let (a, b) = (target(device, size, OUT), target(device, size, OUT));
        let (lit, lens) = (target(device, size, HALO), target(device, size, HALO));
        let mut textures: Vec<(wgpu::Texture, [u32; 2])> = Vec::new();
        let mut at = size;
        for _ in 0..LEVELS {
            at = at.map(|v| (v / 2).max(1));
            textures.push((target(device, at, HALO), at));
        }
        let step = |read: [u32; 2], first: bool| {
            let buffer = uniforms(device, 4);
            queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&[1.0 / read[0] as f32, 1.0 / read[1] as f32, if first { 1.0 } else { 0.0 }, 0.0]));
            buffer
        };
        let mut levels = Vec::new();
        for i in 0..LEVELS {
            let (from, from_size) = if i == 0 { (&lens, size) } else { (&textures[i - 1].0, textures[i - 1].1) };
            let down_step = step(from_size, i == 0);
            let down = bind(device, pipelines.get("wool-down"), &[(0, Bound::Texture(from)), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(&down_step))]);
            let up = (i > 0).then(|| {
                let up_step = step(textures[i].1, false);
                bind(device, pipelines.get("wool-up"), &[(0, Bound::Texture(&textures[i].0)), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(&up_step))])
            });
            levels.push(Level { view: view(&textures[i].0), down, up });
        }
        Wool {
            gbuffer_group: bind(device, pipelines.get("wool-gbuffer"), &[(0, Bound::Uniforms(&params))]),
            light_group: bind(device, pipelines.get("wool-light"), &[(0, Bound::Uniforms(&params)), (1, Bound::Texture(&a)), (2, Bound::Texture(&b)), (3, Bound::Sampler(sampler))]),
            dof_group: bind(device, pipelines.get("wool-dof"), &[(0, Bound::Uniforms(&params)), (1, Bound::Texture(&lit)), (2, Bound::Sampler(sampler))]),
            finish_group: bind(
                device,
                pipelines.get("wool-finish"),
                &[(0, Bound::Uniforms(&params)), (1, Bound::Texture(&lens)), (2, Bound::Texture(&textures[0].0)), (3, Bound::Sampler(sampler))],
            ),
            a: view(&a),
            b: view(&b),
            lit: view(&lit),
            lens: view(&lens),
            levels,
            params,
            size: size.map(|v| v as f32),
            css,
        }
    }

    /// The parameters of one picture at `time`.
    fn floats(&self, backdrop: &Backdrop, time: Time) -> [[f32; 4]; 8] {
        let moved = if time.still { STILL_AT } else { time.moved };
        let [w, h] = self.size;
        let tan_half = (look::FOV.to_radians() / 2.0).tan();
        // Its travel: points a second, as the reference (stitch size times its speed); none with reduced motion.
        let travel = if time.still { 0.0 } else { (moved * look::SPEED * f64::from(look::STITCH) * 0.35) as f32 };
        let intro = (moved / look::INTRO).min(1.0) as f32;
        let ease = 1.0 - (1.0 - intro).powi(3);
        let (base, accent) = yarns(backdrop);
        let day = luminance(base) > 0.35;
        let t = moved as f32;
        let az = look::LIGHT_ANGLE.to_radians() + (t * 0.09).sin() * 0.25;
        let elevation = 0.6f32;
        // The reference's canvas is drawn at its own pixels per point; its lens's widest circle scales with them.
        let dpr = w / self.css[0].max(1.0);
        let grain = look::GRAIN * if time.still { 0.6 } else { 1.0 };
        [
            [w, h, tan_half, look::TILT.to_radians()],
            [self.css[1] / 2.0 / tan_half, look::STITCH, t, intro],
            [travel * 0.35, travel, look::FOLDS, look::FUZZ],
            [base[0], base[1], base[2], 0.0],
            [accent[0], accent[1], accent[2], if day { 1.0 } else { 0.0 }],
            [az.cos() * elevation.cos(), az.sin() * elevation.cos(), elevation.sin(), look::SHEEN],
            [w * 0.5, h * 0.45, look::BLUR * (1.0 + (1.0 - ease) * 3.0), 13.0 * dpr],
            [look::BLOOM * if day { 0.5 } else { 1.0 }, grain, 1.05 * (0.15 + 0.85 * (intro * 2.5).min(1.0)), 0.0],
        ]
    }

    pub(super) fn draw(&mut self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, pipelines: &Made, out: &wgpu::TextureView, backdrop: &Backdrop, time: Time) {
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&self.floats(backdrop, time)));
        let black = wgpu::Color::BLACK;
        pass(encoder, &[&self.a, &self.b], black, pipelines.get("wool-gbuffer"), &self.gbuffer_group, ONCE);
        pass(encoder, &[&self.lit], black, pipelines.get("wool-light"), &self.light_group, ONCE);
        pass(encoder, &[&self.lens], black, pipelines.get("wool-dof"), &self.dof_group, ONCE);
        for level in &self.levels {
            pass(encoder, &[&level.view], black, pipelines.get("wool-down"), &level.down, ONCE);
        }
        // Back up: each level added onto the one above it (the reference's additive blend).
        for i in (1..LEVELS).rev() {
            if let Some(up) = &self.levels[i].up {
                added(encoder, &self.levels[i - 1].view, pipelines.get("wool-up"), up);
            }
        }
        pass(encoder, &[out], black, pipelines.get("wool-finish"), &self.finish_group, ONCE);
    }
}

/// A pass drawn over what `target` holds (blended by its pipeline).
fn added(encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, pipeline: &wgpu::RenderPipeline, group: &wgpu::BindGroup) {
    let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    p.set_pipeline(pipeline);
    p.set_bind_group(0, group, &[]);
    p.draw(0..ONCE.0, 0..ONCE.1);
}

fn luminance([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The yarn and the motif's yarn (linear): the backdrop's ground and its last colour, as the reference's two.
pub(super) fn yarns(backdrop: &Backdrop) -> ([f32; 3], [f32; 3]) {
    let [a, _, c] = backdrop.colors.map(rgb);
    (linear(a), linear(c))
}
