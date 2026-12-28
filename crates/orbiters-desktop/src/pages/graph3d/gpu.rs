//! A graph's marks on the GPU (batch 1233, row 26; batch 1260): balls, with a small picture on them where there is one, and thin
//! links, in one draw, the farthest first, so that what is near covers what is far without a depth buffer. Where they are on the
//! screen is worked out by the page, which needs it anyway for the pointer and the names. Nothing of them is drawn over the corners
//! of the frame they are in, whatever its shape.
//!
//! A page that draws a graph has a [`Canvas`]: its own buffers and the atlas of its pictures, gone with it.
use crate::worlds::{Picture, Pixels};
use eframe::egui_wgpu::{self, wgpu};
use egui::{ColorImage, Rect};
use orbiters_core::locks::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// What a mark is.
pub(crate) const LINK: f32 = 0.0;
pub(crate) const BALL: f32 = 1.0;
/// One of the person's own groups.
pub(crate) const RING: f32 = 2.0;
/// Around the chosen one.
pub(crate) const HALO: f32 = 3.0;
/// The first two in the plane: not shaded.
pub(crate) const FLAT: f32 = 4.0;
pub(crate) const FLAT_RING: f32 = 5.0;

/// A mark: a line from `a` to `b` with half its width and colour at each end, or a ball at `a` of radius `size[0]` (its colour
/// first, the ground's around it second) with the picture `face` (its place in the atlas, how much of it shows). Points of the
/// stage, colours premultiplied as egui's.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Mark {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub size: [f32; 2],
    pub color: [[u8; 4]; 2],
    pub kind: f32,
    pub face: [f32; 3],
}

const SHADER: &str = r#"
struct Stage {
    // The stage's size in points, points a pixel, 1 when the target stores linear colour.
    size: vec2<f32>,
    pixel: f32,
    linear_target: f32,
    // The frame's corners: their shape and how far each reaches (`orbiters_ui::looks::mask`); a picture's side in the atlas.
    corner: vec2<f32>,
    cell: vec2<f32>,
    // The one colour of pictures in the retro theme, and whether they are in it.
    mono: vec4<f32>,
    // How far down the frame its words go: marks are faint under them.
    head: vec4<f32>,
};
@group(0) @binding(0) var<uniform> stage: Stage;
@group(1) @binding(0) var atlas: texture_2d<f32>;
@group(1) @binding(1) var smooth_: sampler;

struct In {
    @location(0) a: vec2<f32>,
    @location(1) b: vec2<f32>,
    @location(2) size: vec2<f32>,
    @location(3) ca: vec4<f32>,
    @location(4) cb: vec4<f32>,
    @location(5) kind: f32,
    @location(6) face: vec3<f32>,
};
struct Out {
    @builtin(position) pos: vec4<f32>,
    // A ball: from its middle, in points. A line: across it, and along it from 0 to 1.
    @location(0) at: vec2<f32>,
    @location(1) @interpolate(flat) size: vec2<f32>,
    @location(2) @interpolate(flat) ca: vec4<f32>,
    @location(3) @interpolate(flat) cb: vec4<f32>,
    @location(4) @interpolate(flat) kind: f32,
    // Where its picture is in the atlas, and how much of it shows.
    @location(5) @interpolate(flat) face: vec3<f32>,
    // On the stage, in points.
    @location(6) stage: vec2<f32>,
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
    out.face = m.face;
    out.stage = p;
    return out;
}

fn covered(inside: f32) -> f32 {
    return clamp(inside / stage.pixel + 0.5, 0.0, 1.0);
}

// How much of a pixel is inside the frame: what lies in it never lies over its corners.
fn in_frame(p: vec2<f32>) -> f32 {
    let reach = stage.corner.y;
    if (stage.corner.x < 0.5 || reach < 0.5) {
        return 1.0;
    }
    // From the nearest corner, along each side.
    let q = min(p, stage.size - p);
    if (q.x >= reach || q.y >= reach) {
        return 1.0;
    }
    let u = (vec2<f32>(reach) - q) / reach;
    if (stage.corner.x < 1.5) {
        return covered(reach - length(u) * reach);
    }
    if (stage.corner.x < 2.5) {
        let u3 = u * u * u;
        let f = dot(u3, u) - 1.0;
        return covered(-f * reach / max(4.0 * length(u3), 0.001));
    }
    if (stage.corner.x < 3.5) {
        return covered((q.x + q.y - reach) * 0.70711);
    }
    return covered(max(q.x, q.y) - reach);
}

fn in_mono(c: vec3<f32>) -> vec3<f32> {
    let light = pow(clamp(dot(c, vec3<f32>(0.299, 0.587, 0.114)), 0.0, 1.0), 0.8);
    let full = stage.mono.rgb;
    let low = mix(full * 0.06, full, pow(min(light / 0.55, 1.0), 1.7));
    return mix(low, full + (vec3<f32>(1.0) - full) * 0.72, max((light - 0.55) / 0.45, 0.0));
}

fn color_of(in: Out, face: vec4<f32>) -> vec4<f32> {
    let flat_ = in.kind > 3.5;
    let ring = (in.kind > 1.5 && in.kind < 2.5) || in.kind > 4.5;
    if (in.kind < 0.5) {
        let w = mix(in.size.x, in.size.y, in.at.y);
        // Thinner than a pixel: fainter, not broken.
        let thin = clamp(2.0 * w / stage.pixel, 0.0, 1.0);
        return mix(in.ca, in.cb, in.at.y) * covered(max(w, 0.5 * stage.pixel) - abs(in.at.x)) * thin;
    }
    let r = in.size.x;
    let d = length(in.at);
    if (in.kind > 2.5 && !flat_) {
        return in.ca * covered(r - d) * covered(d - r + in.size.y);
    }
    // A ball lit from above on the left; the ground's colour around it parts it from what is behind.
    let n = in.at / max(r, 0.001);
    let up = sqrt(max(1.0 - dot(n, n), 0.0));
    let light = dot(vec3<f32>(n.x, n.y, up), vec3<f32>(-0.42, -0.56, 0.714));
    let round = select(smoothstep(2.0, 6.0, r), 0.0, flat_);
    var body = vec4<f32>(in.ca.rgb * mix(1.0, 0.68 + 0.44 * max(light, 0.0), round), in.ca.a);
    let shine = pow(max(light, 0.0), 24.0) * 0.22 * round * in.ca.a;
    body = vec4<f32>(min(body.rgb + shine, vec3<f32>(in.ca.a)), in.ca.a);
    if (in.face.z > 0.0) {
        // Its picture on it, a rim of its own colour left around.
        let rim = clamp(r * 0.11, 1.0, 3.5);
        let lit = mix(1.0, 0.86 + 0.16 * max(light, 0.0), round);
        let on = face * in.ca.a;
        body = mix(body, vec4<f32>(on.rgb * lit, on.a) + body * (1.0 - face.a), covered(r - rim - d) * in.face.z);
        if (ring) {
            // The person's own: a wider rim.
            let gap = covered(d - (r - rim * 2.6)) * covered(r - rim * 1.5 - d);
            body = mix(body, in.cb / max(in.cb.a, 0.001) * in.ca.a, gap);
        }
    } else if (ring) {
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
    // (Outside of any branch: its level follows from its neighbours.)
    let n = clamp(in.at / max(in.size.x, 0.001) * 0.5 + 0.5, vec2<f32>(0.004), vec2<f32>(0.996));
    var face = textureSample(atlas, smooth_, in.face.xy + n * stage.cell);
    if (stage.mono.a > 0.5) {
        face = vec4<f32>(in_mono(face.rgb / max(face.a, 0.001)) * face.a, face.a);
    }
    var c = color_of(in, face) * in_frame(in.stage);
    if (stage.head.x > 0.0) {
        c *= mix(0.1, 1.0, smoothstep(stage.head.x * 0.8, stage.head.x * 1.12, in.stage.y));
    }
    if (stage.linear_target > 0.5) {
        let s = c.rgb / max(c.a, 0.0001);
        let l = select(pow((s + 0.055) / 1.055, vec3<f32>(2.4)), s / 12.92, s <= vec3<f32>(0.04045));
        return vec4<f32>(l * c.a, c.a);
    }
    return c;
}
"#;

/// A link from the edge of the ball at `a` to that of the one at `b` (their middles and radii), and not over the pictures on them;
/// `None` where they touch.
pub(crate) fn between(a: egui::Vec2, ra: f32, b: egui::Vec2, rb: f32) -> Option<([f32; 2], [f32; 2])> {
    let d = b - a;
    let long = d.length();
    (long > ra + rb).then(|| ((a + d * (ra * 0.96 / long)).into(), (b - d * (rb * 0.96 / long)).into()))
}

/// What every graph is drawn with, once a renderer.
struct Gpu {
    /// Which renderer's: what a canvas made on another is made again.
    id: u64,
    pipeline: wgpu::RenderPipeline,
    stage: wgpu::BindGroupLayout,
    atlas: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    linear: bool,
}

impl Gpu {
    fn new(device: &wgpu::Device, target: orbiters_ui::RenderTarget) -> Self {
        static IDS: AtomicU64 = AtomicU64::new(1);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("graph"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) }); // i18n: not shown
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let layout = |entries: &[wgpu::BindGroupLayoutEntry]| device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("graph"), entries }); // i18n: not shown
        let stage = layout(&[entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None })]);
        let atlas = layout(&[
            entry(0, wgpu::ShaderStages::FRAGMENT, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
            entry(1, wgpu::ShaderStages::FRAGMENT, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
        ]);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("graph"), bind_group_layouts: &[Some(&stage), Some(&atlas)], immediate_size: 0 }); // i18n: not shown
        let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x2, 3 => Unorm8x4, 4 => Unorm8x4, 5 => Float32, 6 => Float32x3];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("graph"), // i18n: not shown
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("graph"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, mipmap_filter: wgpu::MipmapFilterMode::Linear, ..Default::default() }); // i18n: not shown
        Self { id: IDS.fetch_add(1, Ordering::Relaxed), pipeline, stage, atlas, sampler, linear: target.format.is_srgb() }
    }
}

/// A canvas on the GPU.
struct Laid {
    of: u64,
    uniform: wgpu::Buffer,
    stage: wgpu::BindGroup,
    marks: wgpu::Buffer,
    texture: wgpu::Texture,
    atlas: wgpu::BindGroup,
    /// The texture is the atlas, not the stand-in of a graph with no picture yet.
    faces: bool,
}

fn marks_buffer(device: &wgpu::Device, marks: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("graph marks"), // i18n: not shown
        size: (marks.max(64) * std::mem::size_of::<Mark>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// The atlas is this wide; as high as it needs to be, up to this.
const ATLAS: u32 = 2048;
/// A picture's smaller copies: seen from afar it is a dozen pixels.
const LEVELS: u32 = 4;

/// The atlas's texture (or, with no picture, one pixel).
fn atlas_of(device: &wgpu::Device, gpu: &Gpu, size: Option<[u32; 2]>) -> (wgpu::Texture, wgpu::BindGroup) {
    let [width, height] = size.unwrap_or([1, 1]);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("graph pictures"), // i18n: not shown
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: if size.is_some() { LEVELS } else { 1 },
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("graph pictures"), // i18n: not shown
        layout: &gpu.atlas,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&gpu.sampler) }],
    });
    (texture, bind)
}

#[derive(Default)]
struct Shared {
    laid: Option<Laid>,
    /// The atlas's size, once a picture is to be in it.
    size: Option<[u32; 2]>,
    /// Pictures to be put in it: where, and each of their sizes.
    coming: Vec<([u32; 2], Vec<ColorImage>)>,
    /// The renderer was made anew: the pictures are to be put in it again.
    lost: bool,
}

/// A picture of the atlas.
struct Cell {
    at: usize,
    /// When it was asked for last, and since when it is there (the page's clock).
    used: f64,
    since: f64,
}

/// A page's graph on the GPU and the pictures on its balls. It holds as many pictures as its atlas has room for, those not asked
/// for the longest going first, each once however many times it is asked for.
pub(crate) struct Canvas {
    shared: Arc<Mutex<Shared>>,
    cells: HashMap<Picture, Cell>,
    free: Vec<usize>,
    /// A picture's side in the atlas (pixels), and how many there may be.
    side: u32,
    room: usize,
    pixels: Pixels,
}

/// How long a picture takes to come up on its ball (seconds).
const COMES: f64 = 0.25;

impl Canvas {
    /// For about `many` balls: a few hundred have pictures that stay sharp when come close to, thousands smaller ones.
    pub fn new(ctx: &egui::Context, backend: Option<crate::backend::Ctl>, many: usize) -> Self {
        let side: u32 = if many <= 250 { 128 } else { 64 };
        let row = ATLAS / side;
        let rows = (many as u32).div_ceil(row).clamp(1, row);
        let room = (row * rows) as usize;
        Self { shared: Arc::default(), cells: HashMap::new(), free: (0..room).rev().collect(), side, room, pixels: Pixels::new(ctx, backend) }
    }

    fn at(&self, cell: usize) -> [u32; 2] {
        let row = (ATLAS / self.side) as usize;
        [(cell % row) as u32 * self.side, (cell / row) as u32 * self.side]
    }
    fn size(&self) -> [u32; 2] {
        [ATLAS, (self.room as u32).div_ceil(ATLAS / self.side) * self.side]
    }

    /// The pictures wanted on this frame (at `now`), the most important first: asks for those that are not there, and gives each one's
    /// [`Mark::face`]. Whether one is still coming up. Those past the atlas's room have none.
    pub fn faces(&mut self, now: f64, live: bool, wanted: &[(usize, Picture)]) -> (HashMap<usize, [f32; 3]>, bool) {
        if std::mem::take(&mut self.shared.locked().lost) {
            self.pixels.forget();
            self.cells.clear();
            self.free = (0..self.room).rev().collect();
        }
        let mut moves = false;
        let wanted = &wanted[..wanted.len().min(self.room)];
        for (_, picture) in wanted {
            match self.cells.get_mut(picture) {
                Some(c) => c.used = now,
                None => self.pixels.want(now, picture),
            }
        }
        for (picture, image) in self.pixels.arrived(now) {
            self.put(&picture, image, now);
        }
        let size = self.size();
        let faces = wanted
            .iter()
            .filter_map(|(i, picture)| {
                let c = self.cells.get(picture)?;
                let k = if live { ((now - c.since) / COMES).clamp(0.0, 1.0) as f32 } else { 1.0 };
                moves |= k < 1.0;
                let at = self.at(c.at);
                // (Never quite nothing: a frame later it is more.)
                Some((*i, [at[0] as f32 / size[0] as f32, at[1] as f32 / size[1] as f32, k.max(0.02)]))
            })
            .collect();
        (faces, moves)
    }

    fn put(&mut self, picture: &Picture, image: ColorImage, now: f64) {
        let at = match self.cells.get(picture) {
            // (Its own again: a stand-in's place taken by the picture itself.)
            Some(c) => (c.at, c.since),
            None => {
                if self.free.is_empty() {
                    let oldest = self.cells.iter().filter(|(_, c)| c.used < now).min_by(|a, b| a.1.used.total_cmp(&b.1.used)).map(|(p, _)| p.clone());
                    let Some(oldest) = oldest else { return };
                    self.pixels.let_go(&oldest);
                    self.free.extend(self.cells.remove(&oldest).map(|c| c.at));
                }
                let Some(at) = self.free.pop() else { return };
                (at, now)
            }
        };
        self.cells.insert(picture.clone(), Cell { at: at.0, used: now, since: at.1 });
        let mut levels = vec![square(&image, self.side as usize)];
        for _ in 1..LEVELS {
            levels.push(halved(levels.last().expect("the first")));
        }
        let (place, size) = (self.at(at.0), self.size());
        let mut shared = self.shared.locked();
        shared.size = Some(size);
        shared.coming.push((place, levels));
    }

    /// Pictures of a page, the bench: made-up ones, nothing read.
    pub fn stand_in(&mut self, of: crate::worlds::StandIn) {
        self.pixels.stand_in(of);
    }

    /// `marks`, the farthest first, over `stage`, whose frame has corners of `radius` (as for a quarter circle) and words down to
    /// `head` (0: none), under which they are faint. Their colours are the
    /// page's own: they become the theme's here.
    pub fn draw(&self, painter: &egui::Painter, stage: Rect, radius: f32, head: f32, mut marks: Vec<Mark>) {
        if orbiters_ui::retro::on() {
            for color in marks.iter_mut().flat_map(|m| &mut m.color) {
                let [r, g, b, a] = *color;
                *color = orbiters_ui::retro::mapped(egui::Color32::from_rgba_premultiplied(r, g, b, a)).to_array();
            }
        }
        let corner = if radius > 0.0 { orbiters_ui::looks::mask(radius, stage.width().min(stage.height())) } else { [0.0; 2] };
        let side = if self.cells.is_empty() { [0.0; 2] } else { let s = self.size(); [self.side as f32 / s[0] as f32, self.side as f32 / s[1] as f32] };
        painter.add(egui_wgpu::Callback::new_paint_callback(stage, Marks { marks, size: [stage.width(), stage.height()], corner, side, head, canvas: self.shared.clone() }));
    }
}

/// The middle of `image` as a square of `side` pixels.
fn square(image: &ColorImage, side: usize) -> ColorImage {
    let [w, h] = image.size;
    if w == 0 || h == 0 {
        return ColorImage::filled([side, side], egui::Color32::TRANSPARENT);
    }
    let cut = w.min(h);
    let (x0, y0) = ((w - cut) / 2, (h - cut) / 2);
    let mut out = Vec::with_capacity(side * side);
    for y in 0..side {
        for x in 0..side {
            // The mean of what a pixel covers; one of the picture's when it is smaller than the place.
            let span = |k: usize| (k * cut / side, ((k + 1) * cut).div_ceil(side));
            let ((ax, bx), (ay, by)) = (span(x), span(y));
            let mut sum = [0u32; 4];
            for v in ay..by {
                for u in ax..bx {
                    let c = image.pixels[(y0 + v) * w + x0 + u].to_array();
                    (0..4).for_each(|k| sum[k] += u32::from(c[k]));
                }
            }
            let n = ((bx - ax) * (by - ay)) as u32;
            let [r, g, b, a] = sum.map(|v| (v / n) as u8);
            out.push(egui::Color32::from_rgba_premultiplied(r, g, b, a));
        }
    }
    ColorImage::new([side, side], out)
}

fn halved(image: &ColorImage) -> ColorImage {
    square(image, image.size[0] / 2)
}

/// The marks of a frame, over the stage (`size` points).
struct Marks {
    marks: Vec<Mark>,
    size: [f32; 2],
    corner: [f32; 2],
    side: [f32; 2],
    head: f32,
    canvas: Arc<Mutex<Shared>>,
}

impl egui_wgpu::CallbackTrait for Marks {
    fn prepare(&self, device: &wgpu::Device, queue: &wgpu::Queue, screen: &egui_wgpu::ScreenDescriptor, _encoder: &mut wgpu::CommandEncoder, resources: &mut egui_wgpu::CallbackResources) -> Vec<wgpu::CommandBuffer> {
        // Made the first time a graph shows, not at the window's start.
        if resources.get::<Gpu>().is_none() {
            let Some(target) = resources.get::<orbiters_ui::RenderTarget>().copied() else { return Vec::new() };
            resources.insert(Gpu::new(device, target));
        }
        let Some(gpu) = resources.get::<Gpu>() else { return Vec::new() };
        let mut shared = self.canvas.locked();
        let shared = &mut *shared;
        if shared.laid.as_ref().is_some_and(|l| l.of != gpu.id) {
            shared.lost |= shared.laid.take().is_some_and(|l| l.faces);
            shared.coming.clear();
        }
        let laid = shared.laid.get_or_insert_with(|| {
            let uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("graph stage"), size: 64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }); // i18n: not shown
            let stage = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("graph stage"), layout: &gpu.stage, entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }] }); // i18n: not shown
            let (texture, atlas) = atlas_of(device, gpu, None);
            Laid { of: gpu.id, uniform, stage, marks: marks_buffer(device, self.marks.len()), texture, atlas, faces: false }
        });
        if !laid.faces && !shared.coming.is_empty() {
            (laid.texture, laid.atlas) = atlas_of(device, gpu, shared.size);
            laid.faces = true;
        }
        for (at, levels) in shared.coming.drain(..) {
            for (level, image) in levels.iter().enumerate() {
                let side = image.size[0] as u32;
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &laid.texture, mip_level: level as u32, origin: wgpu::Origin3d { x: at[0] >> level, y: at[1] >> level, z: 0 }, aspect: wgpu::TextureAspect::All },
                    bytemuck::cast_slice(&image.pixels),
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * side), rows_per_image: Some(side) },
                    wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
                );
            }
        }
        let bytes: &[u8] = bytemuck::cast_slice(&self.marks);
        if bytes.len() as u64 > laid.marks.size() {
            laid.marks = marks_buffer(device, self.marks.len() * 5 / 4);
        }
        let mono = egui_wgpu::mono::now().map_or([0.0; 4], |m| { let [r, g, b] = m.color.map(|c| f32::from(c) / 255.0); [r, g, b, 1.0] });
        let stage = [self.size[0], self.size[1], 1.0 / screen.pixels_per_point, f32::from(gpu.linear), self.corner[0], self.corner[1], self.side[0], self.side[1], mono[0], mono[1], mono[2], mono[3], self.head, 0.0, 0.0, 0.0];
        queue.write_buffer(&laid.uniform, 0, bytemuck::cast_slice(&stage));
        queue.write_buffer(&laid.marks, 0, bytes);
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let Some(gpu) = resources.get::<Gpu>().filter(|_| !self.marks.is_empty()) else { return };
        let shared = self.canvas.locked();
        let Some(laid) = shared.laid.as_ref().filter(|l| l.of == gpu.id) else { return };
        pass.set_pipeline(&gpu.pipeline);
        pass.set_bind_group(0, &laid.stage, &[]);
        pass.set_bind_group(1, &laid.atlas, &[]);
        pass.set_vertex_buffer(0, laid.marks.slice(..));
        pass.draw(0..4, 0..self.marks.len() as u32);
    }
}
