//! Cached quarter-resolution glow background: exact same three drifting Gaussian blobs, vignette and 1-LSB
//! pixel dither as [`crate::glow`], rendered into a tiny 1/4-res HDR (`Rgba16Float`) texture only when the
//! blobs' `DECOR_FPS` step, mood spring or window size changes, then blitted in one opaque textured triangle
//! with per-pixel dither. Cuts full-screen `erfc_approx` + `exp` + `length` ALU by 16x on update frames and
//! 100% on static/scroll frames while staying visually indistinguishable (blobs have 110–130 pt blur sigma).

use crate::tries::Tries;
use crate::anim::{self, ease, Spring};
use crate::glow::Mood;
use egui::{Color32, Id, Painter, Rect};
use egui_wgpu::wgpu;

fn palette(mood: Mood) -> [[u8; 4]; 3] {
    let a = |r: u8, g: u8, b: u8, alpha: f32| [r, g, b, (alpha * 0.28 * 255.0).round() as u8];
    match mood {
        Mood::Idle => [a(162, 89, 247, 0.55), a(79, 137, 255, 0.42), a(72, 230, 255, 0.22)],
        Mood::Recording => [a(255, 77, 109, 0.42), a(189, 101, 255, 0.45), a(255, 138, 92, 0.2)],
        Mood::Importing => [a(72, 230, 255, 0.4), a(116, 102, 255, 0.45), a(60, 242, 154, 0.18)],
    }
}

struct Blob {
    center: [f32; 2],
    radius: [f32; 2],
    blur: f32,
    x: [f32; 3],
    y: [f32; 3],
    scale: [f32; 3],
    period: f64,
}

const BLOBS: [Blob; 3] = [
    Blob { center: [0.155, 0.13], radius: [0.275, 0.35], blur: 110.0, x: [0.0, 80.0, -30.0], y: [0.0, 40.0, 90.0], scale: [1.0, 1.12, 0.95], period: 22.0 },
    Blob { center: [0.86, 0.38], radius: [0.24, 0.30], blur: 120.0, x: [0.0, -70.0, 20.0], y: [0.0, 60.0, -20.0], scale: [1.0, 0.92, 1.1], period: 26.0 },
    Blob { center: [0.525, 0.975], radius: [0.225, 0.275], blur: 130.0, x: [0.0, 60.0, -60.0], y: [0.0, -40.0, 10.0], scale: [1.0, 1.15, 1.0], period: 30.0 },
];

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct FieldUniforms {
    size: [f32; 4],
    base: [f32; 4],
    blob_pos: [[f32; 4]; 3],
    blob_color: [[f32; 4]; 3],
    blob_blur: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct BlitUniforms {
    /// dither amplitude, grain seed, linear target (1.0), unused.
    params: [f32; 4],
}

pub(super) const FIELD_SHADER: &str = r#"
struct Glow {
    size: vec4<f32>,
    base: vec4<f32>,
    blob_pos: array<vec4<f32>, 3>,
    blob_color: array<vec4<f32>, 3>,
    blob_blur: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Glow;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    var out: VsOut;
    out.pos = vec4<f32>(p[i], 0.0, 1.0);
    out.uv = vec2<f32>(p[i].x * 0.5 + 0.5, 0.5 - p[i].y * 0.5);
    return out;
}

fn erfc_approx(x: f32) -> f32 {
    let z = abs(x);
    let t = 1.0 / (1.0 + 0.3275911 * z);
    let y = t * (0.254829592 + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429)))) * exp(-z * z);
    return select(2.0 - y, y, x >= 0.0);
}

fn coverage(p: vec2<f32>, k: u32) -> f32 {
    let c = u.blob_pos[k].xy * u.size.xy;
    let r = max(u.blob_pos[k].zw * u.size.xy, vec2<f32>(1.0, 1.0));
    let d = p - c;
    let q = length(d / r);
    var dist = -min(r.x, r.y);
    if (q > 1e-4) {
        dist = (q - 1.0) * length(d) / q;
    }
    let s = max(u.blob_blur[k], 0.5);
    return 0.5 * erfc_approx(dist / (s * 1.41421356));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let p = in.uv * u.size.xy;
    var col = u.base.rgb;
    for (var k = 0u; k < 3u; k = k + 1u) {
        let a = u.blob_color[k].a * coverage(p, k);
        col = mix(col, u.blob_color[k].rgb, a);
    }
    let q = (in.uv - vec2<f32>(0.5, 0.5)) * 2.0;
    let rr = length(q) / 1.41421356;
    col = mix(col, u.base.rgb, clamp((rr - 0.35) / 0.65, 0.0, 1.0) * u.base.w);
    return vec4<f32>(col, 1.0);
}
"#;

pub(super) const BLIT_SHADER: &str = r#"
struct Blit {
    params: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Blit;
@group(0) @binding(1) var field: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    var out: VsOut;
    out.pos = vec4<f32>(p[i], 0.0, 1.0);
    out.uv = vec2<f32>(p[i].x * 0.5 + 0.5, 0.5 - p[i].y * 0.5);
    return out;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var col = textureSampleLevel(field, samp, in.uv, 0.0).rgb;
    let n = fract(52.9829189 * fract(dot(in.pos.xy, vec2<f32>(0.06711056, 0.00583715))));
    col = max(col + vec3<f32>((n - 0.5) * u.params.x), vec3<f32>(0.0));
    if (u.params.z > 0.5) {
        col = srgb_to_linear(col);
    }
    return vec4<f32>(col, 1.0);
}
"#;

const FIELD_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

pub(super) struct GlowCache {
    field_pipeline: wgpu::RenderPipeline,
    blit_pipeline: wgpu::RenderPipeline,
    field_uniforms: wgpu::Buffer,
    field_bind: wgpu::BindGroup,
    blit_uniforms: wgpu::Buffer,
    target_size: [u32; 2],
    target_view: Option<wgpu::TextureView>,
    blit_bind: Option<wgpu::BindGroup>,
    last_field: Option<FieldUniforms>,
    last_blit: Option<BlitUniforms>,
    pass: u64,
    again: Option<(wgpu::Buffer, wgpu::BindGroup)>,
}

impl GlowCache {
    fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat, msaa_samples: u32) -> Self {
        let field_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("orbiters glow field"), // i18n: not shown
            source: crate::tries::text(FIELD_SHADER.into()),
        });
        let field_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("orbiters glow field"), // i18n: not shown
            layout: None,
            vertex: wgpu::VertexState { module: &field_mod, entry_point: Some("vs_main"), buffers: &[], compilation_options: Default::default() },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &field_mod,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState { format: FIELD_FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let blit_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("orbiters glow blit"), // i18n: not shown
            source: crate::tries::text(BLIT_SHADER.into()),
        });
        let blit_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("orbiters glow blit"), // i18n: not shown
            layout: None,
            vertex: wgpu::VertexState { module: &blit_mod, entry_point: Some("vs_main"), buffers: &[], compilation_options: Default::default() },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState { count: msaa_samples.max(1), mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: &blit_mod,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState { format: target_format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let zero_field: FieldUniforms = bytemuck::Zeroable::zeroed();
        let field_uniforms = egui_wgpu::buffer_init(device, &wgpu::util::BufferInitDescriptor {
            label: Some("orbiters glow field uniforms"), // i18n: not shown
            contents: bytemuck::bytes_of(&zero_field),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let field_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("orbiters glow field"), // i18n: not shown
            layout: &field_pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: field_uniforms.as_entire_binding() }],
        });
        let zero_blit: BlitUniforms = bytemuck::Zeroable::zeroed();
        let blit_uniforms = egui_wgpu::buffer_init(device, &wgpu::util::BufferInitDescriptor {
            label: Some("orbiters glow blit uniforms"), // i18n: not shown
            contents: bytemuck::bytes_of(&zero_blit),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        Self {
            field_pipeline,
            blit_pipeline,
            field_uniforms,
            field_bind,
            blit_uniforms,
            target_size: [0, 0],
            target_view: None,
            blit_bind: None,
            last_field: None,
            last_blit: None,
            pass: 0,
            again: None,
        }
    }

    pub(super) fn release_target(&mut self) -> bool {
        let had = self.target_view.is_some();
        self.target_view = None;
        self.blit_bind = None;
        self.again = None;
        self.target_size = [0, 0];
        self.last_field = None;
        had
    }

    pub(super) fn pass(&self) -> u64 {
        self.pass
    }

    /// What tells its picture apart from another moment's.
    pub(super) fn stamp(&self, h: &mut impl std::hash::Hasher) {
        h.write(bytemuck::bytes_of(&self.last_field.unwrap_or(bytemuck::Zeroable::zeroed())));
    }

    /// The bind group to draw it with through `pipeline`, into gamma-encoded colours.
    pub(super) fn again(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pipeline: &wgpu::RenderPipeline, sampler: &wgpu::Sampler) -> Option<wgpu::BindGroup> {
        let view = self.target_view.as_ref()?;
        let [dither, seed, _, _] = self.last_blit?.params;
        let blit = BlitUniforms { params: [dither, seed, 0.0, 0.0] };
        let (uniforms, bind) = self.again.get_or_insert_with(|| super::again_of(device, pipeline, bytemuck::bytes_of(&blit), view, sampler));
        queue.write_buffer(uniforms, 0, bytemuck::bytes_of(&blit));
        Some(bind.clone())
    }
}

fn srgb(c: u8) -> f32 {
    c as f32 / 255.0
}

const WHAT: &str = "glow behind the page"; // i18n: not shown (the log)

/// Makes the glow; where it is refused the page has its plain ground until it is not.
fn made(device: &wgpu::Device, resources: &mut egui_wgpu::CallbackResources) {
    let Some(onto) = resources.get::<super::BackgroundResources>().map(|r| r.onto) else { return };
    let device = device.clone();
    Tries::first(resources, WHAT, move || {
        let glow = crate::tries::make(&device, || GlowCache::new(&device, onto.format, onto.samples))?;
        Ok(Box::new(move |r: &mut egui_wgpu::CallbackResources| {
            if let Some(res) = r.get_mut::<super::BackgroundResources>() {
                res.glow = Some(glow);
            }
        }))
    });
}

struct CachedGlowCallback {
    field: FieldUniforms,
    quarter_size: [u32; 2],
    pass: u64,
    rect: Rect,
}

impl egui_wgpu::CallbackTrait for CachedGlowCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(res) = resources.get::<super::BackgroundResources>() else { return Vec::new() };
        if res.glow.is_none() && !Tries::of(resources).waits(WHAT) {
            made(device, resources);
        }
        let Some(res) = resources.get_mut::<super::BackgroundResources>() else { return Vec::new() };
        let linear = res.linear_target;
        let Some(cache) = res.glow.as_mut() else { return Vec::new() };
        cache.pass = self.pass;
        let limit = device.limits().max_texture_dimension_2d.max(1);
        let qsize = [self.quarter_size[0].clamp(1, limit), self.quarter_size[1].clamp(1, limit)];
        if cache.target_view.is_none() || cache.target_size != qsize {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("orbiters glow cache"), // i18n: not shown
                size: wgpu::Extent3d { width: qsize[0], height: qsize[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FIELD_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = tex.create_view(&Default::default());
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("orbiters glow blit"), // i18n: not shown
                layout: &cache.blit_pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: cache.blit_uniforms.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&res.sampler) },
                ],
            });
            cache.target_size = qsize;
            cache.target_view = Some(view);
            cache.blit_bind = Some(bind);
            cache.again = None;
            cache.last_field = None;
        }
        if cache.last_field != Some(self.field) {
            queue.write_buffer(&cache.field_uniforms, 0, bytemuck::bytes_of(&self.field));
            if let Some(view) = &cache.target_view {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("orbiters glow field"), // i18n: not shown
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&cache.field_pipeline);
                pass.set_bind_group(0, &cache.field_bind, &[]);
                pass.draw(0..3, 0..1);
            }
            cache.last_field = Some(self.field);
        }
        let blit = BlitUniforms { params: [self.field.size[2], self.field.size[3], if linear { 1.0 } else { 0.0 }, 0.0] };
        if cache.last_blit != Some(blit) {
            queue.write_buffer(&cache.blit_uniforms, 0, bytemuck::bytes_of(&blit));
            cache.last_blit = Some(blit);
        }
        res.painted(super::What::Glow, self.rect, self.pass);
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let Some(cache) = resources.get::<super::BackgroundResources>().and_then(|r| r.glow.as_ref()) else { return };
        let Some(bind) = &cache.blit_bind else { return };
        pass.set_pipeline(&cache.blit_pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Paints the cached quarter-resolution Orbiters glow over `rect` for `mood`.
pub fn paint_glow(painter: &Painter, rect: Rect, mood: Mood) {
    let ctx = painter.ctx();
    if crate::tries::plain(ctx, WHAT) {
        painter.rect_filled(rect, 0.0, crate::theme::ink_950());
        return;
    }
    let t = anim::clock(ctx, anim::DECOR_FPS);
    let mut blob_pos = [[0.0f32; 4]; 3];
    let mut blob_color = [[0.0f32; 4]; 3];
    let mut blob_blur = [0.0f32; 4];
    let w = rect.width().max(1.0);
    let h = rect.height().max(1.0);
    for (k, (b, target)) in BLOBS.iter().zip(palette(mood)).enumerate() {
        let phase = ease::mirror(t, b.period);
        let x = ease::keyframes(phase, &b.x, ease::in_out);
        let y = ease::keyframes(phase, &b.y, ease::in_out);
        let s = ease::keyframes(phase, &b.scale, ease::in_out);
        blob_pos[k] = [b.center[0] + x / w, b.center[1] + y / h, b.radius[0] * s, b.radius[1] * s];
        let c = anim::spring(ctx, Id::unique(("orbiters-glow", k)), target.map(srgb), Spring::SLOW);
        blob_color[k] = [c[0], c[1], c[2], c[3].clamp(0.0, 1.0)];
        blob_blur[k] = b.blur;
    }
    let base = Color32::from_rgb(0x04, 0x04, 0x05);
    let field = FieldUniforms {
        size: [w, h, 0.008, 0.0],
        base: [srgb(base.r()), srgb(base.g()), srgb(base.b()), 0.85],
        blob_pos,
        blob_color,
        blob_blur,
    };
    let ppp = ctx.pixels_per_point();
    let qw = ((w * ppp / 8.0).round() as u32).max(1);
    let qh = ((h * ppp / 8.0).round() as u32).max(1);
    painter.add(egui_wgpu::Callback::new_paint_callback(
        rect,
        CachedGlowCallback { field, quarter_size: [qw, qh], pass: ctx.cumulative_pass_nr(), rect },
    ));
}
