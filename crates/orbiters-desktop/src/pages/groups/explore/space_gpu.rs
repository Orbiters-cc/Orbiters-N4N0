//! The 3D graph's marks on the GPU (batch 1233, row 26): groups as shaded balls and links as thin lines, in one draw, the
//! farthest first, so that what is near covers what is far without a depth buffer. Where they are on the screen is worked
//! out beside ([`super::space`]), which needs it anyway for the pointer and the names.
use eframe::egui_wgpu::{self, wgpu};

/// What a mark is.
pub(super) const LINK: f32 = 0.0;
pub(super) const BALL: f32 = 1.0;
/// One of the person's own groups.
pub(super) const RING: f32 = 2.0;
/// Around the chosen group.
pub(super) const HALO: f32 = 3.0;

/// A mark: a line from `a` to `b` with half its width and colour at each end, or a ball at `a` of radius `size[0]` (its colour
/// first, the ground's around it second). Points of the stage, colours premultiplied as egui's.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Mark {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub size: [f32; 2],
    pub color: [[u8; 4]; 2],
    pub kind: f32,
}

const SHADER: &str = r#"
struct Stage {
    // The stage's size in points, points a pixel, 1 when the target stores linear colour.
    size: vec2<f32>,
    pixel: f32,
    linear_target: f32,
};
@group(0) @binding(0) var<uniform> stage: Stage;

struct In {
    @location(0) a: vec2<f32>,
    @location(1) b: vec2<f32>,
    @location(2) size: vec2<f32>,
    @location(3) ca: vec4<f32>,
    @location(4) cb: vec4<f32>,
    @location(5) kind: f32,
};
struct Out {
    @builtin(position) pos: vec4<f32>,
    // A ball: from its middle, in points. A line: across it, and along it from 0 to 1.
    @location(0) at: vec2<f32>,
    @location(1) @interpolate(flat) size: vec2<f32>,
    @location(2) @interpolate(flat) ca: vec4<f32>,
    @location(3) @interpolate(flat) cb: vec4<f32>,
    @location(4) @interpolate(flat) kind: f32,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32, m: In) -> Out {
    let corner = vec2<f32>(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0;
    var out: Out;
    var p = m.a;
    if (m.kind < 0.5) {
        let d = m.b - m.a;
        let along = d / max(length(d), 0.001);
        let across = vec2<f32>(-along.y, along.x);
        let half_width = max(m.size.x, m.size.y) + stage.pixel;
        let t = corner.x * 0.5 + 0.5;
        p = mix(m.a, m.b, t) + across * corner.y * half_width;
        out.at = vec2<f32>(corner.y * half_width, t);
    } else {
        let r = m.size.x + m.size.y + stage.pixel;
        p = m.a + corner * r;
        out.at = corner * r;
    }
    out.pos = vec4<f32>(p.x / stage.size.x * 2.0 - 1.0, 1.0 - p.y / stage.size.y * 2.0, 0.0, 1.0);
    out.size = m.size;
    out.ca = m.ca;
    out.cb = m.cb;
    out.kind = m.kind;
    return out;
}

fn covered(inside: f32) -> f32 {
    return clamp(inside / stage.pixel + 0.5, 0.0, 1.0);
}

fn color_of(in: Out) -> vec4<f32> {
    if (in.kind < 0.5) {
        let w = mix(in.size.x, in.size.y, in.at.y);
        // Thinner than a pixel: fainter, not broken.
        let thin = clamp(2.0 * w / stage.pixel, 0.0, 1.0);
        return mix(in.ca, in.cb, in.at.y) * covered(max(w, 0.5 * stage.pixel) - abs(in.at.x)) * thin;
    }
    let r = in.size.x;
    let d = length(in.at);
    if (in.kind > 2.5) {
        return in.ca * covered(r - d) * covered(d - r + in.size.y);
    }
    // A ball lit from above on the left; the ground's colour around it parts it from what is behind.
    let n = in.at / max(r, 0.001);
    let up = sqrt(max(1.0 - dot(n, n), 0.0));
    let light = dot(vec3<f32>(n.x, n.y, up), vec3<f32>(-0.42, -0.56, 0.714));
    let round = smoothstep(2.0, 6.0, r);
    var body = vec4<f32>(in.ca.rgb * mix(1.0, 0.68 + 0.44 * max(light, 0.0), round), in.ca.a);
    let shine = pow(max(light, 0.0), 24.0) * 0.22 * round * in.ca.a;
    body = vec4<f32>(min(body.rgb + shine, vec3<f32>(in.ca.a)), in.ca.a);
    if (in.kind > 1.5) {
        // The person's own: a ring around the ground's colour, touched with its own.
        let band = clamp(r * 0.3, 1.4, 6.0);
        let core = in.cb / max(in.cb.a, 0.001) * in.ca.a;
        body = mix(body, mix(core, in.ca, 0.2), covered(r - band - d));
    }
    let edge = covered(r - d);
    return body * edge + in.cb * (1.0 - edge) * covered(r + in.size.y - d);
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    let c = color_of(in);
    if (stage.linear_target > 0.5) {
        let s = c.rgb / max(c.a, 0.0001);
        let l = select(pow((s + 0.055) / 1.055, vec3<f32>(2.4)), s / 12.92, s <= vec3<f32>(0.04045));
        return vec4<f32>(l * c.a, c.a);
    }
    return c;
}
"#;

struct Gpu {
    pipeline: wgpu::RenderPipeline,
    stage: wgpu::Buffer,
    bind: wgpu::BindGroup,
    marks: wgpu::Buffer,
    linear: bool,
}

/// Marks the buffer holds from the start: a full graph's.
const ROOM: usize = orbiters_core::group_explore::NODES_MAX + orbiters_core::group_explore::LINKS_MAX + 8;

fn marks_buffer(device: &wgpu::Device, marks: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("group graph marks"), // i18n: not shown
        size: (marks * std::mem::size_of::<Mark>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Gpu {
    fn new(device: &wgpu::Device, target: orbiters_ui::RenderTarget) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("group graph"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) }); // i18n: not shown
        let stage = device.create_buffer(&wgpu::BufferDescriptor { label: Some("group graph stage"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }); // i18n: not shown
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("group graph"), // i18n: not shown
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("group graph"), // i18n: not shown
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: stage.as_entire_binding() }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("group graph"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 }); // i18n: not shown
        let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x2, 3 => Unorm8x4, 4 => Unorm8x4, 5 => Float32];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("group graph"), // i18n: not shown
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Mark>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &attributes })],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState { count: target.msaa_samples.max(1), mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState { format: target.format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, stage, bind, marks: marks_buffer(device, ROOM), linear: target.format.is_srgb() }
    }
}

/// The marks of a frame, over the stage (`size` points).
pub(super) struct Marks {
    pub marks: Vec<Mark>,
    pub size: [f32; 2],
}

impl egui_wgpu::CallbackTrait for Marks {
    fn prepare(&self, device: &wgpu::Device, queue: &wgpu::Queue, screen: &egui_wgpu::ScreenDescriptor, _encoder: &mut wgpu::CommandEncoder, resources: &mut egui_wgpu::CallbackResources) -> Vec<wgpu::CommandBuffer> {
        // Made the first time a 3D graph shows, not at the window's start.
        if resources.get::<Gpu>().is_none() {
            let Some(target) = resources.get::<orbiters_ui::RenderTarget>().copied() else { return Vec::new() };
            resources.insert(Gpu::new(device, target));
        }
        let Some(gpu) = resources.get_mut::<Gpu>() else { return Vec::new() };
        let bytes: &[u8] = bytemuck::cast_slice(&self.marks);
        if bytes.len() as u64 > gpu.marks.size() {
            gpu.marks = marks_buffer(device, self.marks.len());
        }
        queue.write_buffer(&gpu.stage, 0, bytemuck::cast_slice(&[self.size[0], self.size[1], 1.0 / screen.pixels_per_point, f32::from(gpu.linear)]));
        queue.write_buffer(&gpu.marks, 0, bytes);
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let Some(gpu) = resources.get::<Gpu>().filter(|_| !self.marks.is_empty()) else { return };
        pass.set_pipeline(&gpu.pipeline);
        pass.set_bind_group(0, &gpu.bind, &[]);
        pass.set_vertex_buffer(0, gpu.marks.slice(..));
        pass.draw(0..4, 0..self.marks.len() as u32);
    }
}
