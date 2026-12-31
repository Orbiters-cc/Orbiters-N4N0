//! The avatar's picture: the graphics card, the stage, and the shot of it round the place under its feet.
use crate::moves;
use crate::world::{P, Size, p};
use orbiters_character::format::Character;
use orbiters_character::light::Light;
use orbiters_character::player::Player;
use orbiters_character::stage::{Area, Made, Pipes, Rich, Shot, Stage};
use std::sync::Arc;

pub struct Card {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}
impl Card {
    #[cfg(windows)]
    pub fn instance() -> wgpu::Instance {
        let mut how = wgpu::BackendOptions::default();
        // A picture with clear places in it needs the compositor's own way to a window.
        how.dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
        wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            flags: wgpu::InstanceFlags::empty(),
            backend_options: how,
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display: None,
        })
    }
    #[cfg(windows)]
    pub fn new(instance: wgpu::Instance, surface: Option<&wgpu::Surface<'static>>) -> anyhow::Result<Self> {
        let ask = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: surface, ..Default::default() };
        let adapter = pollster::block_on(instance.request_adapter(&ask))?;
        // What is on the card counts as this process's own memory too. In the smallest blocks: larger ones stay half empty for as long as it is
        // out. And a table for thousands of views, not for the million a card can have, which takes 32 MB as the device is made.
        let memory_hints = wgpu::MemoryHints::Manual { suballocated_device_memory_block_size: (4 << 20)..(4 << 20) };
        let required_limits = wgpu::Limits { max_non_sampler_bindings: 16_384, ..wgpu::Limits::default() };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits, memory_hints, ..Default::default() }))?;
        Ok(Self { instance, adapter, device, queue })
    }
}

pub struct Figure {
    pub stage: Stage,
    pub player: Player,
    pub light: Light,
}
/// The longest side of its coloured pictures and of the others: it stands a few hundred pixels tall at most, but for the leap out of
/// the app's window and back into it.
const PICTURES: [u32; 2] = [512, 256];

impl Figure {
    /// `hidden`: its meshes that are off, of which nothing is made.
    pub fn new(card: &Card, c: &Character, hidden: &[bool]) -> anyhow::Result<Self> {
        let pipes = Arc::new(Pipes::new(&card.device));
        // (One with everything off is made whole, and shows nothing.)
        let without = if hidden.len() >= c.meshes.len() && hidden.iter().all(|h| *h) { &[][..] } else { hidden };
        let made = Made { largest: PICTURES, without };
        let (mut stage, player) = Stage::made(&card.device, &card.queue, pipes, c, &made, &|| false)?.ok_or_else(|| anyhow::anyhow!("it cannot stand"))?;
        stage.hidden = hidden.to_vec();
        // As small as it is here nobody sees these, and they cost a third of its picture.
        stage.rich = Rich { hollows: false, flares: false };
        Ok(Self { stage, player, light: daylight() })
    }
    /// In every movement as rich as in the app's window, or as plain as it is out here, small.
    pub fn as_at_home(&mut self, on: bool) {
        self.stage.rich = if on { Rich::default() } else { Rich { hollows: false, flares: false } };
    }
    /// Everything its first picture needs that takes long, a second on some computers: this large, seen by nobody.
    pub fn gets_ready(&mut self, card: &Card, size: Size) {
        self.player.advance_with(0.0, |ctx| moves::at_home(ctx, 0.0));
        self.as_at_home(true);
        let (_, s) = shot(size, p(0.0, 0.0), self.player.rig.body.height);
        let mut enc = card.device.create_command_encoder(&Default::default());
        self.stage.draw(&card.device, &card.queue, &mut enc, &self.player, &self.light, &s);
        let sent = card.queue.submit([enc.finish()]);
        let _ = card.device.poll(wgpu::PollType::Wait { submission_index: Some(sent), timeout: Some(std::time::Duration::from_secs(5)) });
    }
    pub fn size(&self, hip: f32) -> Size {
        Size::new(hip, self.player.rig.body.top)
    }
}

/// What of a picture somebody would see change: places on the body, pixels, and its face.
#[derive(Default)]
pub struct Seen {
    at: Vec<P>,
    face: Vec<Shape>,
    before: Vec<P>,
    face_before: Vec<Shape>,
    /// How fast the fastest place goes, pixels a second: up at once, down by and by.
    pub speed: f32,
}
/// What nobody sees of a movement this slow and this small, pixels.
const STEP: f32 = 0.45;
/// The end of a tail is soft: a step shows less there. (By the places in [`Seen::differs`].)
fn sharp(place: usize) -> f32 {
    match place {
        13 => 0.7,
        14 => 0.4,
        _ => 1.0,
    }
}
/// It looks about for itself at least this often, seconds.
pub const LONGEST: f32 = 0.2;
type Shape = ((usize, usize), f32);
/// The most any shape differs by; one that is not named is at 0.
fn apart(a: &[Shape], b: &[Shape]) -> f32 {
    let of = |v: &[Shape], k: (usize, usize)| v.iter().find(|s| s.0 == k).map_or(0.0, |s| s.1);
    a.iter().chain(b).map(|s| (of(a, s.0) - of(b, s.0)).abs()).fold(0.0, f32::max)
}
impl Seen {
    /// Whether the picture has to be drawn: something moved by a quarter of a pixel since the last one that was.
    pub fn differs(&mut self, p: &Player, z: Size, base: P, grounded: f32, quiet: f32, dt: f32) -> bool {
        use orbiters_character::rig::Part::*;
        let f = &p.frame;
        let u = p.rig.unit;
        let mut at: Vec<P> = [Hips, Chest, Head, EarTipL, EarTipR, ForearmL, ForearmR, HandL, HandR, ShinL, ShinR, BallL, BallR, TailMid, TailTip]
            .iter()
            .map(|q| p.rig.part(&p.skel, *q).0)
            // Eyes and nose, by where they point.
            .chain([(Head, 0.2), (EyeL, 0.06), (EyeR, 0.06)].map(|(q, far)| {
                let (a, turn) = p.rig.part(&p.skel, q);
                a + turn * orbiters_character::glam::Vec3::Z * far * u
            }))
            .map(|v| base - crate::world::p(v.x, v.y) * (z.hip / u))
            .collect();
        at.push(crate::world::p(z.hip, grounded * 20.0));
        let far = if self.before.len() == at.len() { at.iter().zip(&self.before).enumerate().map(|(k, (a, b))| (*a - *b).long() * sharp(k)).fold(0.0, f32::max) } else { f32::MAX };
        self.speed = (far / dt.max(1e-3)).min(1e4).max(self.speed * (-dt / 0.1).exp());
        self.before.clone_from(&at);
        let face: Vec<Shape> = p.shaped.iter().map(|s| (s.0, s.1)).chain([((usize::MAX, 0), f.skin.opacity * 20.0)]).collect();
        // A blink, a smile that comes: quick, though no place moves.
        if apart(&face, &self.face_before) > 1.8 * dt.max(1e-3) {
            self.speed = self.speed.max(STEP * 60.0);
        }
        self.face_before.clone_from(&face);
        let still = f.props.is_empty() && f.meshes.is_empty() && f.fx.is_empty() && f.backs.is_empty()
            && at.len() == self.at.len() && at.iter().zip(&self.at).enumerate().all(|(k, (a, b))| (*a - *b).long() * sharp(k) < STEP * (0.9 + 0.55 * quiet))
            && apart(&face, &self.face) < 0.07 + 0.11 * quiet;
        if !still {
            (self.at, self.face) = (at, face);
        }
        !still
    }
    /// How long until the next look at it, seconds: it goes on by a step nobody sees as one.
    pub fn wait(&self, quiet: f32) -> f32 {
        (STEP * (1.0 + 0.6 * quiet) / self.speed.max(1e-3)).min(0.13 + (LONGEST - 0.13) * quiet)
    }
}

/// The overlay's picture round the place under the avatar: how far it goes to each side, up and down, hip heights.
pub const WIDE: f32 = 1.75;
pub const ABOVE: f32 = 2.75;
pub const BELOW: f32 = 1.05;

/// How large that is in whole pixels.
pub fn extent(z: Size) -> [u32; 2] {
    [(2.0 * WIDE * z.hip).ceil() as u32, ((ABOVE + BELOW) * z.hip).ceil() as u32]
}
/// Its top left corner on the desktop for this place, and the shot in it: what is left of whole pixels is the shot's.
pub fn shot(z: Size, base: P, height: f32) -> ([i32; 2], Shot) {
    let [w, h] = extent(z);
    let corner = p((base.x - WIDE * z.hip).floor(), (base.y - ABOVE * z.hip).floor());
    let s = Shot { page: [w as f32, h as f32], x: base.x - corner.x, floor: base.y - corner.y, tall: height * z.hip };
    ([corner.x as i32, corner.y as i32], s)
}
/// On somebody's desktop, whatever is behind it: plain and a little from the front.
pub fn daylight() -> Light {
    use orbiters_character::glam::Vec3;
    let l = Light::default();
    Light { above: Vec3::new(0.62, 0.63, 0.65), rim_l: Vec3::splat(1.5), rim_r: Vec3::splat(1.2), ..l }
}
/// The light for how plainly it stands on something.
pub fn lit(l: &Light, grounded: f32) -> Light {
    Light { shadow: l.shadow * grounded * 0.45, contact: l.contact * grounded, ..*l }
}

/// Takes the finished picture to where it is shown, clear all round it.
pub struct Blit {
    pipe: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    at: wgpu::Buffer,
}
impl Blit {
    pub fn new(d: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
            ],
        });
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(
                "struct At { at: vec4f, shown: vec4f }
                @group(0) @binding(0) var<uniform> a: At;
                @group(0) @binding(1) var pic: texture_2d<f32>;
                @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
                    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
                    return vec4f(p * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0);
                }
                @fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f {
                    let q = vec2i(floor(p.xy)) - vec2i(a.at.xy);
                    if (any(q < vec2i(0)) || any(q >= vec2i(a.at.zw))) { return vec4f(0.0); }
                    return textureLoad(pic, q, 0) * a.shown.x;
                }"
                .into(),
            ),
        });
        let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipe = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &m, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module: &m, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(format.into())] }),
            multiview_mask: None,
            cache: None,
        });
        let at = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: 32, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Self { pipe, layout, at }
    }
    /// `shown`: how much of it is there, 0 to 1, over what is behind it.
    pub fn draw(&self, c: &Card, enc: &mut wgpu::CommandEncoder, to: &wgpu::TextureView, stage: &Stage, area: Option<Area>, shown: f32) {
        let bind = stage.picture().zip(area).map(|((view, _), a)| {
            let at = [a.x as f32, a.y as f32, a.width as f32, a.height as f32, shown, 0.0, 0.0, 0.0];
            c.queue.write_buffer(&self.at, 0, &at.map(f32::to_ne_bytes).concat());
            c.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: self.at.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(view) }],
            })
        });
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: to, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })],
            ..Default::default()
        });
        if let Some(b) = &bind {
            pass.set_pipeline(&self.pipe);
            pass.set_bind_group(0, b, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
