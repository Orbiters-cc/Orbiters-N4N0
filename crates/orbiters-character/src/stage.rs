//! The character drawn on a graphics device: skinned, lit by the page's light ([`Light`]) and the animation's own, with what the
//! animation brings, into a picture just large enough for it, transparent where there is nothing.
//!
//! Everything of the avatar's is made by [`Stage::new`], on whatever thread; [`Stage::draw`] writes this moment's bones and
//! records the passes. The picture is in the screen's own values with its transparency multiplied in, as egui takes it.
use crate::clock::takes;
use crate::expand::{Corner, Expand, Quad};
use crate::format::{Alpha, Character, Cull, Material, RIMS, Shading};
use crate::frame::{Camera, Skin, Space};
use crate::fx::Fx;
use crate::acts::Still;
use crate::light::Light;
use crate::measure::{Body, Missing};
use crate::mesh::{Laid, Model, Morphs, Piece};
use crate::pictures;
use crate::player::Player;
use crate::props::{Prop, Solid};
use crate::rig::{Part, Rig};
use crate::thing_stage::{MeshCorner, Meshes};
use glam::camera::lh::proj::directx::{orthographic, perspective};
use glam::camera::lh::view::look_to_mat4;
use glam::{DMat3, DVec3, Mat4, Quat, Vec2, Vec3, Vec4};
use std::future::Future as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

pub mod bend;
pub mod worn;
mod upload;
use upload::Upload;

const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// What the page gets.
pub const PAGE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth16Unorm;
const SHADOW: u32 = 1536;
const SAMPLES: u32 = 4;
const ECHOES: usize = 4;
const THINGS: usize = 64;
/// No picture is larger than this on the card: an avatar on Home is about a thousand pixels tall.
pub const LARGEST_PICTURE: u32 = 1024;
/// How much of an avatar is made for the card.
#[derive(Clone, Copy, Debug)]
pub struct Made<'a> {
    /// The longest side of its coloured pictures, and of the others: how it shines, its small bumps.
    pub largest: [u32; 2],
    /// Its meshes that will not be shown: nothing of those is made. (It is measured with them all the same.)
    pub without: &'a [bool],
}
impl Default for Made<'_> {
    fn default() -> Self {
        Self { largest: [LARGEST_PICTURE; 2], without: &[] }
    }
}
impl Made<'_> {
    /// The materials that something of it shows.
    fn used<'c>(&'c self, c: &'c Character) -> impl Iterator<Item = &'c Material> {
        let without: &'c [bool] = self.without;
        let shown = c.meshes.iter().enumerate().filter(move |(k, _)| without.get(*k) != Some(&true));
        shown.flat_map(|(_, m)| &m.submeshes).filter(|s| s.count >= 3).filter_map(move |s| c.materials.get(s.material))
    }
}
/// How strongly what is brighter than white glows.
const GLOW: f32 = 0.13;
/// How open each place is: one number.
const OPEN: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;
/// How dark what is closed in gets, and how far round it that is looked for, in hip heights.
const CLOSED: f32 = 0.95;
const ROUND: f32 = 0.42;
/// How fast it closes.
const DEEP: f32 = 60.0;
/// The parts of a picture that are drawn begin and end on multiples of this many pixels: the glow's smallest level is that much smaller.
const GRID: u32 = 32;
/// How far outside of the body's part its glow is still looked for, pixels.
const HALO: u32 = 128;
/// How far a face goes round the middle between its eyes, of the way from there down to the shoulders.
const FACE: f32 = 0.62;

/// What makes the picture richer and is not needed for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rich {
    /// What is closed in is darker: under a chin, between arm and side.
    pub hollows: bool,
    /// Very bright things flare in the lens.
    pub flares: bool,
}
impl Default for Rich {
    fn default() -> Self {
        Self { hollows: true, flares: true }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    vp: Mat4,
    light_vp: Mat4,
    cam: Vec4,
    right: Vec4,
    up: Vec4,
    key_dir: Vec4,
    key: Vec4,
    rim_l_dir: Vec4,
    rim_l: Vec4,
    rim_r_dir: Vec4,
    rim_r: Vec4,
    above: Vec4,
    around: Vec4,
    below: Vec4,
    lamp: Vec4,
    lamp_color: Vec4,
    blobs: [Vec4; 8],
    axes: [Vec4; 8],
    size: Vec4,
    edge: Vec4,
    flash: Vec4,
    lens: Vec4,
    root: Vec4,
    behind: [Vec4; 4],
    back: Mat4,
    rich: Vec4,
    face: Vec4,
    bulk: [Vec4; 4],
    cast: Vec4,
    part: Vec4,
    halo: Vec4,
    ground: [Vec4; 3],
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SkinU {
    rim: Vec4,
    fill: Vec4,
    edge: Vec4,
    how: Vec4,
    smear: Vec4,
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ThingU {
    m: Mat4,
    color: Vec4,
    glow: Vec4,
    size: Vec4,
    metal: Vec4,
}

/// What every avatar on one device shares: the pipelines, each made when it is first needed.
pub struct Pipes {
    globals: wgpu::BindGroupLayout,
    globals_shadow: wgpu::BindGroupLayout,
    avatar: wgpu::BindGroupLayout,
    material: wgpu::BindGroupLayout,
    pub(crate) things: wgpu::BindGroupLayout,
    pub(crate) picture: wgpu::BindGroupLayout,
    post: wgpu::BindGroupLayout,
    page: wgpu::BindGroupLayout,
    depths: wgpu::BindGroupLayout,
    modules: [wgpu::ShaderModule; 6],
    clamp: wgpu::Sampler,
    pub(crate) repeat: wgpu::Sampler,
    compare: wgpu::Sampler,
    /// None: the graphics card, or its shaders' compiler, refused it ([`Self::again`]).
    made: [OnceLock<Option<wgpu::RenderPipeline>>; Pipe::COUNT],
    /// Those refused that were made after all.
    later: [OnceLock<wgpu::RenderPipeline>; Pipe::COUNT],
    refused: Mutex<Refused>,
    /// Refused, or this graphics card has nothing like it: why.
    bends: OnceLock<Result<bend::Bends, &'static str>>,
    /// For the test: whatever is made is refused.
    #[cfg(test)]
    short: std::sync::atomic::AtomicBool,
}

/// What is not there yet, and why, until that was told.
#[derive(Default)]
struct Refused {
    which: Vec<(Pipe, usize)>,
    why: Option<wgpu::Error>,
    /// It was told: whoever heard it asks for all of them again.
    told: bool,
    /// How many were made after all.
    came: usize,
}

/// What `make` makes, or why it was refused. wgpu notes an error in its scope as it happens: the answers are there at once.
fn watched<T>(d: &wgpu::Device, make: impl FnOnce() -> T) -> Result<T, wgpu::Error> {
    let scopes = [wgpu::ErrorFilter::Validation, wgpu::ErrorFilter::OutOfMemory, wgpu::ErrorFilter::Internal].map(|f| d.push_error_scope(f));
    let made = make();
    let answers = scopes.into_iter().rev().map(|s| match std::pin::pin!(s.pop()).poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
        std::task::Poll::Ready(e) => e,
        std::task::Poll::Pending => None,
    });
    cause(answers).map_or(Ok(made), Err)
}

/// The first of them, the innermost scope's. The outermost only says what follows from it: that something invalid was used. (Each is asked.)
fn cause(answers: impl Iterator<Item = Option<wgpu::Error>>) -> Option<wgpu::Error> {
    answers.fold(None, |first, e| first.or(e))
}

/// Those of the avatar come three in a row: culling its backs, its fronts, nothing. The whole ones are for pieces without holes while
/// nothing of the body is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pipe {
    Solid = 0,
    DepthOnly = 3,
    Through = 6,
    SolidWhole = 9,
    First = 12,
    Soft = 15,
    ShadowWhole = 18,
    Shadow,
    ThingShadow,
    Thing,
    ThingGlass,
    MeshShadow,
    Mesh,
    MeshDepth,
    MeshGlass,
    Ground,
    Fx,
    Back,
    Bright,
    Down,
    Up,
    Hollow,
    Page,
}
impl Pipe {
    const COUNT: usize = Pipe::Page as usize + 1;
}
const AVATAR: usize = 0;
const THING: usize = 1;
const FX: usize = 2;
const POST: usize = 3;
const MESH: usize = 4;
const HOLLOW: usize = 5;

/// The shaders' texts, whole: for the tests that compile them as a release build does.
pub fn shaders() -> [(&'static str, String); 6] {
    let common = concat!(include_str!("shaders/shade.wgsl"), include_str!("shaders/common.wgsl"));
    [
        ("character", format!("{common}{}", include_str!("shaders/avatar.wgsl"))),
        ("character things", format!("{common}{}", include_str!("shaders/things.wgsl"))),
        ("character effects", format!("{common}{}", include_str!("shaders/fx.wgsl"))),
        ("character picture", format!("{common}{}", include_str!("shaders/post.wgsl"))),
        ("character meshes", format!("{common}{}", include_str!("shaders/mesh.wgsl"))),
        ("character hollows", format!("{common}{}", include_str!("shaders/hollow.wgsl"))),
    ]
}

fn cull_at(c: Cull) -> usize {
    match c {
        Cull::Back => 0,
        Cull::Front => 1,
        Cull::Off => 2,
    }
}

impl Pipes {
    pub fn new(d: &wgpu::Device) -> Self {
        use wgpu::ShaderStages as S;
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let uniform = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
        let storage = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None };
        let tex = |sample_type| wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false };
        let float = tex(wgpu::TextureSampleType::Float { filterable: true });
        let filtering = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let layout = |label: &str, entries: &[wgpu::BindGroupLayoutEntry]| d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries });
        let first = [entry(0, S::VERTEX_FRAGMENT, uniform), entry(1, S::FRAGMENT, filtering)];
        let shadows = [entry(2, S::FRAGMENT, tex(wgpu::TextureSampleType::Depth)), entry(3, S::FRAGMENT, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison))];
        let sampler = |address, compare, anisotropy_clamp| {
            d.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: address,
                address_mode_v: address,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                compare,
                anisotropy_clamp,
                ..Default::default()
            })
        };
        Self {
            globals: layout("character frame", &[first[0], first[1], shadows[0], shadows[1]]),
            globals_shadow: layout("character shadow frame", &first),
            avatar: layout("character", &[entry(0, S::VERTEX, storage), entry(1, S::VERTEX, storage), entry(2, S::VERTEX_FRAGMENT, storage)]),
            material: layout(
                "character material",
                &[entry(0, S::VERTEX_FRAGMENT, uniform), entry(1, S::FRAGMENT, float), entry(2, S::FRAGMENT, filtering), entry(3, S::FRAGMENT, float), entry(4, S::FRAGMENT, float), entry(5, S::FRAGMENT, float), entry(6, S::FRAGMENT, float), entry(7, S::FRAGMENT, float), entry(8, S::FRAGMENT, float)],
            ),
            things: layout("character things", &[entry(0, S::VERTEX_FRAGMENT, storage)]),
            picture: layout("character thing", &[entry(0, S::FRAGMENT, float), entry(1, S::FRAGMENT, filtering)]),
            post: layout("character picture", &[entry(0, S::FRAGMENT, float), entry(1, S::FRAGMENT, float)]),
            page: layout("character page", &[entry(0, S::FRAGMENT, float), entry(1, S::FRAGMENT, float), entry(2, S::FRAGMENT, float)]),
            depths: layout(
                "character depths",
                &[entry(0, S::FRAGMENT, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: true })],
            ),
            modules: shaders().map(|(label, text)| d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(label), source: wgpu::ShaderSource::Wgsl(text.into()) })),
            clamp: sampler(wgpu::AddressMode::ClampToEdge, None, 1),
            repeat: sampler(wgpu::AddressMode::Repeat, None, 8),
            compare: sampler(wgpu::AddressMode::ClampToEdge, Some(wgpu::CompareFunction::LessEqual), 1),
            made: std::array::from_fn(|_| OnceLock::new()),
            later: std::array::from_fn(|_| OnceLock::new()),
            refused: Mutex::default(),
            bends: OnceLock::new(),
            #[cfg(test)]
            short: Default::default(),
        }
    }

    /// None where it was refused: what it draws is left out.
    fn get(&self, d: &wgpu::Device, p: Pipe, cull: usize) -> Option<&wgpu::RenderPipeline> {
        let i = p as usize + cull;
        let made = self.made[i].get_or_init(|| {
            watched(d, || self.make(d, p, cull))
                .map_err(|why| {
                    let mut r = self.lacking();
                    r.which.push((p, cull));
                    r.why.get_or_insert(why);
                })
                .ok()
        });
        made.as_ref().or_else(|| self.later[i].get())
    }

    fn lacking(&self) -> std::sync::MutexGuard<'_, Refused> {
        self.refused.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether any was refused and is not there yet.
    pub fn lacks(&self) -> bool {
        !self.lacking().which.is_empty()
    }

    /// Why one was refused, told once: whoever hears it asks [`Self::again`] until that is done, and for what is refused meanwhile too.
    pub fn why(&self) -> Option<wgpu::Error> {
        let mut r = self.lacking();
        if r.told {
            return None;
        }
        r.told = r.why.is_some();
        r.why.take()
    }

    /// How many of those refused were made after all: what was drawn before that is to be drawn anew.
    pub fn came(&self) -> usize {
        self.lacking().came
    }

    /// Makes what was refused once more. On a worker, after a while: memory was short.
    pub fn again(&self, d: &wgpu::Device) -> Result<(), wgpu::Error> {
        loop {
            let (p, cull) = {
                let mut r = self.lacking();
                let Some(next) = r.which.first() else {
                    (r.told, r.why) = (false, None);
                    return Ok(());
                };
                *next
            };
            let made = watched(d, || self.make(d, p, cull))?;
            let _ = self.later[p as usize + cull].set(made);
            let mut r = self.lacking();
            r.which.retain(|w| *w != (p, cull));
            r.came += 1;
        }
    }

    /// Makes every pipeline an avatar with these ways of culling needs, several at a time.
    pub fn ready(&self, d: &wgpu::Device, culls: [bool; 3]) {
        let mut all: Vec<(Pipe, usize)> = [Pipe::ShadowWhole, Pipe::Shadow, Pipe::ThingShadow, Pipe::Thing, Pipe::ThingGlass, Pipe::Ground, Pipe::Fx, Pipe::Back, Pipe::Bright, Pipe::Down, Pipe::Up, Pipe::Hollow, Pipe::Page].map(|p| (p, 0)).into();
        for c in (0..3).filter(|c| culls[*c]) {
            all.extend([Pipe::First, Pipe::SolidWhole, Pipe::Solid, Pipe::DepthOnly, Pipe::Soft, Pipe::Through].map(|p| (p, c)));
        }
        at_once(all.len(), |i| {
            self.get(d, all[i].0, all[i].1);
        });
    }

    /// Makes those only this animation needs, which [`Self::ready`] leaves out. On a worker, before it plays.
    pub fn ready_for(&self, d: &wgpu::Device, act: &crate::acts::Act) {
        if act.brings != crate::acts::Brings::Nothing {
            let all = [Pipe::MeshShadow, Pipe::Mesh, Pipe::MeshDepth, Pipe::MeshGlass];
            at_once(all.len(), |i| {
                self.get(d, all[i], 0);
            });
        }
    }

    fn make(&self, d: &wgpu::Device, p: Pipe, cull: usize) -> wgpu::RenderPipeline {
        use wgpu::CompareFunction::{Always, LessEqual};
        const CORNERS: [wgpu::VertexAttribute; 7] =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Uint32, 2 => Snorm16x4, 3 => Snorm16x4, 4 => Float32x2, 5 => Uint16x4, 6 => Unorm16x4];
        const SOLID: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
        const MESHED: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4];
        const EFFECT: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4, 4 => Float32];
        let over = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let culls = [Some(wgpu::Face::Back), Some(wgpu::Face::Front), None][cull];
        let (body, thing) = (Some(&self.avatar), Some(&self.things));
        struct How<'a> {
            module: usize,
            vs: &'a str,
            fs: Option<&'a str>,
            second: Option<&'a wgpu::BindGroupLayout>,
            cull: Option<wgpu::Face>,
            depth: Option<(bool, wgpu::CompareFunction)>,
            blend: Option<wgpu::BlendState>,
            format: wgpu::TextureFormat,
            shadow: bool,
        }
        let base = How { module: THING, vs: "vs", fs: Some("fs"), second: None, cull: None, depth: Some((true, LessEqual)), blend: None, format: HDR, shadow: false };
        let post = |fs, format| How { module: POST, vs: "vs_full", fs: Some(fs), second: Some(&self.post), depth: None, format, ..base };
        let h = match p {
            Pipe::Solid | Pipe::SolidWhole | Pipe::DepthOnly => How { module: AVATAR, second: body, cull: culls, ..base },
            Pipe::First => How { module: AVATAR, vs: "vs_first", fs: Some("fs_first"), second: body, cull: culls, ..base },
            Pipe::Through => How { module: AVATAR, second: body, cull: culls, depth: Some((false, LessEqual)), blend: over, ..base },
            Pipe::Soft => How { module: AVATAR, second: body, cull: culls, blend: over, ..base },
            Pipe::ShadowWhole => How { module: AVATAR, vs: "vs_shadow_whole", fs: None, second: body, shadow: true, ..base },
            Pipe::Shadow => How { module: AVATAR, vs: "vs_shadow", fs: Some("fs_shadow"), second: body, shadow: true, ..base },
            Pipe::ThingShadow => How { vs: "vs_shadow", fs: None, second: thing, shadow: true, ..base },
            Pipe::Thing => How { second: thing, ..base },
            Pipe::ThingGlass => How { second: thing, cull: Some(wgpu::Face::Back), depth: Some((false, LessEqual)), blend: over, ..base },
            // (People's own models have their triangles any way round.)
            Pipe::MeshShadow => How { module: MESH, vs: "vs_mesh_shadow", fs: Some("fs_mesh_shadow"), second: thing, shadow: true, ..base },
            Pipe::Mesh | Pipe::MeshDepth => How { module: MESH, vs: "vs_mesh", fs: Some("fs_mesh"), second: thing, ..base },
            Pipe::MeshGlass => How { module: MESH, vs: "vs_mesh", fs: Some("fs_mesh"), second: thing, depth: Some((false, LessEqual)), blend: over, ..base },
            Pipe::Ground => How { vs: "vs_ground", fs: Some("fs_ground"), depth: Some((false, LessEqual)), blend: over, ..base },
            Pipe::Fx => How { module: FX, vs: "vs_fx", fs: Some("fs_fx"), depth: Some((false, LessEqual)), blend: over, ..base },
            Pipe::Back => How { module: FX, vs: "vs_fx", fs: Some("fs_fx"), depth: Some((false, Always)), blend: over, ..base },
            Pipe::Bright => post("fs_bright", HDR),
            Pipe::Down => post("fs_down", HDR),
            Pipe::Up => post("fs_up", HDR),
            Pipe::Hollow => How { module: HOLLOW, vs: "vs_hollow", fs: Some("fs_hollow"), second: Some(&self.depths), depth: None, format: OPEN, ..base },
            Pipe::Page => How { second: Some(&self.page), ..post("fs_page", PAGE) },
        };
        let mut layouts = vec![Some(if h.shadow { &self.globals_shadow } else { &self.globals })];
        layouts.extend(h.second.map(Some));
        if h.module == AVATAR {
            layouts.push(Some(&self.material));
        } else if h.module == MESH {
            layouts.push(Some(&self.picture));
        }
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &layouts, immediate_size: 0 });
        let (stride, attributes): (usize, &[wgpu::VertexAttribute]) = match h.module {
            AVATAR => (size_of::<crate::mesh::Vertex>(), &CORNERS),
            FX => (size_of::<Corner>(), &EFFECT),
            MESH => (size_of::<MeshCorner>(), &MESHED),
            _ => (24, &SOLID),
        };
        let buffers = [Some(wgpu::VertexBufferLayout { array_stride: stride as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes })];
        let flat = h.module == POST || h.module == HOLLOW;
        let bare = flat || p == Pipe::Ground;
        let write_mask = if matches!(p, Pipe::First | Pipe::DepthOnly | Pipe::MeshDepth) { wgpu::ColorWrites::empty() } else { wgpu::ColorWrites::ALL };
        let target = [Some(wgpu::ColorTargetState { format: h.format, blend: h.blend, write_mask })];
        #[cfg(test)]
        let h = How { vs: if self.short.load(Ordering::Relaxed) { "none" } else { h.vs }, ..h };
        d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("character"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &self.modules[h.module], entry_point: Some(h.vs), compilation_options: Default::default(), buffers: if bare { &[] } else { &buffers } },
            // Unity's front faces are clockwise.
            primitive: wgpu::PrimitiveState {
                topology: if p == Pipe::Ground { wgpu::PrimitiveTopology::TriangleStrip } else { wgpu::PrimitiveTopology::TriangleList },
                front_face: wgpu::FrontFace::Cw,
                cull_mode: h.cull,
                ..Default::default()
            },
            depth_stencil: h.depth.map(|(write, compare)| wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(write),
                depth_compare: Some(compare),
                stencil: Default::default(),
                bias: if h.shadow { wgpu::DepthBiasState { constant: 2, slope_scale: 1.5, clamp: 0.0 } } else { Default::default() },
            }),
            multisample: wgpu::MultisampleState { count: if h.shadow || flat { 1 } else { SAMPLES }, ..Default::default() },
            fragment: h.fs.map(|fs| wgpu::FragmentState {
                module: &self.modules[h.module],
                entry_point: Some(fs),
                compilation_options: wgpu::PipelineCompilationOptions { constants: if p == Pipe::SolidWhole { &[("whole", 1.0)] } else { &[] }, ..Default::default() },
                targets: if h.shadow { &[] } else { &target },
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}

fn corners([a, b]: [Vec3; 2]) -> impl Iterator<Item = Vec3> {
    (0..8).map(move |k| Vec3::new([a.x, b.x][k & 1], [a.y, b.y][k >> 1 & 1], [a.z, b.z][k >> 2]))
}

/// `n` small jobs on a few threads.
fn at_once(n: usize, job: impl Fn(usize) + Sync) {
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 6).min(n);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some(i) = Some(next.fetch_add(1, Ordering::Relaxed)).filter(|i| *i < n) {
                    job(i);
                }
            });
        }
    });
}

/// A light before the character is seen in the lens itself: a thin line of light across it, a veil round it, and faint rounds on
/// the way from it through the lens' middle.
fn flares(own: &crate::frame::OwnLight, s: &Sight, shot: &Shot, u: f32, time: f32) -> Vec<Fx> {
    use crate::fx::{Anchor, Dot, Sprite};
    let bright = own.glare.max_element();
    let at = own.lamp * u;
    // (One behind it is hidden by it.)
    if bright <= 0.0 || own.lamp.z < 0.0 {
        return vec![];
    }
    let Some(seen) = s.at(at) else { return vec![] };
    let mid = Vec2::new(shot.x, shot.floor - shot.tall * 0.5);
    let hue = own.glare / own.glare.max_element().max(1e-4);
    // Before everything else, `along` the way to the middle.
    let on_lens = |along: f32| {
        let (eye, dir) = s.ray(seen.lerp(mid, along));
        let far = (at - eye).dot(s.fwd) - 0.6 * u;
        Anchor::At((eye + dir * (far / dir.dot(s.fwd).max(0.1))) / u)
    };
    // (A flame is never quite still, nor is what it does to the lens.)
    let alive = 1.0 + 0.10 * (time * 9.0).sin() + 0.06 * (time * 23.0).sin();
    let light = bright * alive;
    let (white, warm) = (Vec3::ONE, Vec3::new(1.0, 0.72, 0.38));
    let one = |along: f32, size: f32, stretch: Vec3, color: Vec3, alpha: f32, dot: Dot| Fx::Sprite(Sprite { at: on_lens(along), size, stretch, color: color.extend(alpha * light), dot, ..Sprite::default() });
    // Soft and short: a glow that leans sideways, never a line across the character.
    let wide = 0.42 + 0.06 * alive;
    vec![
        one(0.0, 0.8, Vec3::ZERO, hue, 0.085, Dot::Soft),
        one(0.0, 0.085, s.right * wide, hue, 0.26, Dot::Soft),
        one(0.0, 0.020, s.right * wide * 0.8, hue.lerp(white, 0.5), 0.34, Dot::Soft),
        one(0.45, 0.050, Vec3::ZERO, hue.lerp(warm, 0.2), 0.24, Dot::Soft),
        one(0.80, 0.075, Vec3::ZERO, hue, 0.08, Dot::Ring),
        one(1.30, 0.034, Vec3::ZERO, hue.lerp(warm, 0.6), 0.26, Dot::Soft),
        one(1.75, 0.120, Vec3::ZERO, hue.lerp(warm, 0.3), 0.06, Dot::Ring),
    ]
}

/// Where the character stands on the page, in the page's pixels from its top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    /// The page's size: nothing is drawn outside.
    pub page: [f32; 2],
    /// Under the middle of the character, and the ground's height.
    pub x: f32,
    pub floor: f32,
    /// How tall it stands, from the ground to the top of its head.
    pub tall: f32,
}

impl Shot {
    /// What a still shows, on this one's body.
    fn of(s: &Still, p: &Player, size: [u32; 2]) -> Self {
        let on = |y: f32| p.rig.fit(Space::Stage, Vec3::new(0.0, y, 0.0)).y;
        let body = &p.rig.body;
        // With the ears, where the head is whole.
        let high = if s.high >= Body::REFERENCE.height { on(s.high).max(body.top.min(on(s.high) + 0.35) + 0.04) } else { on(s.high) };
        let low = on(s.low);
        let page = size.map(|s| s as f32);
        let unit = page[1] / (high - low).max(0.1);
        Self { page, x: page[0] * 0.5 + s.x * unit, floor: page[1] + low * unit, tall: body.height * unit }
    }
}

/// The part of the page the picture covers, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

fn pixels(a: Area) -> Vec4 {
    Vec4::new(a.x as f32, a.y as f32, a.width as f32, a.height as f32)
}

/// What takes a pixel of the picture at `area` to the ground, hip heights from `root` ([`Globals::ground`]). `vp` is [`Sight::vp`].
fn ground_seen(vp: &Mat4, area: Area, root: Vec3, u: f32, here: bool) -> [Vec4; 3] {
    let vp = vp.as_dmat4();
    // The ground's x, z and 1 to the picture's pixels, over w.
    let [x, z, o] = [Vec4::new(u, 0.0, 0.0, 0.0), Vec4::new(0.0, 0.0, u, 0.0), root.extend(1.0)].map(|v| {
        let c = vp * v.as_dvec4();
        DVec3::new(c.x - f64::from(area.x) * c.w, c.y - f64::from(area.y) * c.w, c.w)
    });
    let to = DMat3::from_cols(x, z, o);
    // (Seen exactly from its side there is none of it.)
    let back = if to.determinant().abs() > 1e-9 { to.inverse() } else { DMat3::ZERO };
    let [a, b, c] = [back.x_axis, back.y_axis, back.z_axis].map(|c| c.as_vec3());
    [a.extend(0.0), b.extend(0.0), c.extend(f32::from(u8::from(here)))]
}

/// The camera on the page: `vp` takes metres to the page's pixels (x, y down, depth 0 to 1, over w).
#[derive(Clone, Copy, Debug)]
pub struct Sight {
    pub eye: Vec3,
    pub fwd: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub vp: Mat4,
    /// The lens' middle and its height, in the page's pixels.
    pub lens: [f32; 3],
}

fn seen_by(c: &Camera, u: f32, time: f32) -> (Vec3, Vec3, Vec3, Vec3, Mat4) {
    let shake = crate::anim::noise3(time * 7.0, 40.0, 60, 77) * c.shake;
    let (yaw, pitch) = ((c.yaw + shake.x * 0.5).to_radians(), (c.pitch + shake.y * 0.5).to_radians());
    let dir = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-pitch) * Vec3::Z;
    let fov = c.fov.clamp(4.0, 100.0).to_radians();
    let dist = c.height.max(0.05) * u * 0.5 / (fov * 0.5).tan();
    let eye = c.target * u + shake * 0.014 * u + dir * dist;
    let fwd = -dir;
    let up0 = Quat::from_axis_angle(fwd, (c.roll + shake.z * 0.7).to_radians()) * Vec3::Y;
    let right = up0.cross(fwd).normalize();
    let up = fwd.cross(right);
    let near = (dist - 3.5 * u).max(dist * 0.08);
    (eye, fwd, right, up, perspective(fov, 1.0, near, dist + 3.5 * u) * look_to_mat4(eye, fwd, up))
}

impl Sight {
    pub fn new(p: &Player, s: &Shot) -> Self {
        let u = p.rig.unit;
        // The animations' usual camera sees the ground at the lane's and the top of the head where it is asked for.
        let usual = seen_by(&Camera::default(), u, 0.0).4;
        let y = |h: f32| usual.project_point3(Vec3::Y * h * u).y;
        let tall = 2.0 * s.tall / (y(p.rig.body.height) - y(0.0)).max(0.1);
        let lens = [s.x, s.floor + y(0.0) * tall * 0.5, tall];
        let (eye, fwd, right, up, vp) = seen_by(&p.frame.camera, u, p.time);
        let to_page = Mat4::from_translation(Vec3::new(lens[0], lens[1], 0.0)) * Mat4::from_scale(Vec3::new(tall * 0.5, -tall * 0.5, 1.0));
        Self { eye, fwd, right, up, vp: to_page * vp, lens }
    }

    /// Metres to the page's pixels; none behind the viewer.
    pub fn at(&self, p: Vec3) -> Option<Vec2> {
        let c = self.vp * p.extend(1.0);
        (c.w > 1e-3).then(|| Vec2::new(c.x, c.y) / c.w)
    }

    /// The eye and the way to what is seen at this pixel of the page.
    pub fn ray(&self, at: Vec2) -> (Vec3, Vec3) {
        let far = self.vp.inverse() * Vec4::new(at.x, at.y, 1.0, 1.0);
        (self.eye, (far.truncate() / far.w - self.eye).normalize_or(self.fwd))
    }

    /// Where a pixel of the page is for the character ([`crate::ctx::Around`]), hip heights: in the plane it stands in, or on the
    /// ground before that where it is lower. `unit`: its rig's.
    pub fn place(&self, at: Vec2, unit: f32) -> Vec3 {
        let (eye, dir) = self.ray(at);
        let far = |from: f32, way: f32| if way < -1e-4 { -from / way } else { f32::MAX };
        let far = far(eye.z, dir.z).min(far(eye.y, dir.y)).min(12.0 * unit);
        (eye + dir * far) / unit
    }
}

/// The finished picture.
struct Picture {
    size: [u32; 2],
    out: wgpu::Texture,
    shown: wgpu::TextureView,
}
/// What the body and what it brings are drawn in, only as large as they are.
struct Targets {
    size: [u32; 2],
    msaa: wgpu::TextureView,
    depth: wgpu::TextureView,
    hdr: wgpu::TextureView,
    plain: wgpu::BindGroup,
    /// How open each place is, half as large, and the depths that is seen from.
    open: wgpu::TextureView,
    depths: wgpu::BindGroup,
    glow: Option<Glow>,
}
struct Glow {
    size: [u32; 2],
    mips: Vec<wgpu::TextureView>,
    ups: Vec<wgpu::TextureView>,
    down: Vec<wgpu::BindGroup>,
    up: Vec<wgpu::BindGroup>,
    page: wgpu::BindGroup,
}

struct Shape {
    v: wgpu::Buffer,
    i: wgpu::Buffer,
    n: u32,
}

/// One of an avatar's pieces and how it is drawn.
#[derive(Clone, Copy)]
struct Cut {
    piece: Piece,
    /// First index and count when seen by the wearer, without their own head.
    eyes: [u32; 2],
    cull: usize,
    /// One can see through it.
    through: bool,
    /// It hides what is behind it all the same ([`Alpha::Soft`]).
    soft: bool,
    /// Its picture leaves no holes in it.
    whole: bool,
    /// Where it shows: before the person's eyes, in their mirror.
    seen: crate::format::Seen,
}

impl Cut {
    /// Its material lies like this over what is behind it.
    fn lies(&mut self, alpha: Alpha) {
        (self.through, self.soft, self.whole) = (alpha.through(), alpha == Alpha::Soft, alpha == Alpha::Opaque);
    }
}

/// Which pipeline draws a piece: `kind` where all are drawn alike, none for the body as it is; `entire` while nothing of the body is
/// gone.
fn pipe_for(kind: Option<Pipe>, c: &Cut, entire: bool) -> (Pipe, usize) {
    match kind {
        Some(Pipe::Shadow) => (if c.whole && entire { Pipe::ShadowWhole } else { Pipe::Shadow }, 0),
        Some(Pipe::DepthOnly) if c.whole && entire => (Pipe::First, c.cull),
        Some(k) => (k, c.cull),
        None if c.soft => (Pipe::Soft, c.cull),
        None if c.through => (Pipe::Through, c.cull),
        None => (if c.whole && entire { Pipe::SolidWhole } else { Pipe::Solid }, c.cull),
    }
}

/// What an avatar is made of on the card: the same for all that draw it.
struct Avatar {
    materials: Vec<wgpu::BindGroup>,
    pieces: Vec<Cut>,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    reach: Vec<Option<[Vec3; 2]>>,
    casts: Vec<Option<[Vec3; 2]>>,
    bones: usize,
    morphs: Morphs,
    /// None: its corners stay as they are.
    laid: Option<Arc<[Option<Laid>]>>,
    shines: bool,
    /// What is behind it shows through it, as through one body.
    clear: bool,
}

/// One avatar on the card.
pub struct Stage {
    pipes: Arc<Pipes>,
    globals: wgpu::Buffer,
    bind: wgpu::BindGroup,
    bind_shadow: wgpu::BindGroup,
    palette: wgpu::Buffer,
    morph: wgpu::Buffer,
    skins: wgpu::Buffer,
    avatar: wgpu::BindGroup,
    materials: Vec<wgpu::BindGroup>,
    pieces: Vec<Cut>,
    /// The depth of all that hides something is drawn first, so that only what is seen is shaded: for cards that share the computer's
    /// memory. The fast ones lose a little by it, and Apple's find out by themselves what is hidden.
    depth_first: bool,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    things: wgpu::Buffer,
    things_bind: wgpu::BindGroup,
    solids: Vec<((Solid, u32), Shape)>,
    meshes: Option<Meshes>,
    fx: Option<(wgpu::Buffer, wgpu::Buffer, usize)>,
    shadow: wgpu::TextureView,
    out: Option<Picture>,
    targets: Option<Targets>,
    /// The box round each bone's corners at rest; and round every corner that has anything of it, which no corner leaves.
    reach: Vec<Option<[Vec3; 2]>>,
    casts: Vec<Option<[Vec3; 2]>>,
    bones: usize,
    morphs: Morphs,
    laid: Option<Arc<[Option<Laid>]>>,
    shines: bool,
    /// ([`Avatar::clear`])
    clear: bool,
    /// Of the graphics card, what is the avatar's own.
    bytes: u64,
    pub rich: Rich,
    /// The avatar's meshes that are not shown (none said: shown), and one that is pointed at: it is seen through everything of its
    /// own place, shown or not.
    pub hidden: Vec<bool>,
    pub pointed: Option<usize>,
    /// Since when the picture, and what the body is drawn in, are much larger than needed.
    roomy: [Option<f32>; 2],
    // Kept for their room.
    matrices: Vec<Mat4>,
    moved: Vec<[[f32; 4]; 2]>,
}

pub(crate) fn buffer(d: &wgpu::Device, label: &str, size: usize, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    d.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (size.max(16) as u64).next_multiple_of(16),
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
fn filled(d: &wgpu::Device, q: &wgpu::Queue, label: &str, data: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
    let to = buffer(d, label, data.len(), usage);
    q.write_buffer(&to, 0, &data[..data.len() & !3]);
    to
}
pub(crate) fn bound(d: &wgpu::Device, label: &str, layout: &wgpu::BindGroupLayout, resources: &[wgpu::BindingResource]) -> wgpu::BindGroup {
    let entries: Vec<_> = resources.iter().enumerate().map(|(i, r)| wgpu::BindGroupEntry { binding: i as u32, resource: r.clone() }).collect();
    d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(label), layout, entries: &entries })
}
fn target(d: &wgpu::Device, label: &str, [w, h]: [u32; 2], samples: u32, format: wgpu::TextureFormat) -> wgpu::Texture {
    let read = if samples > 1 && format != DEPTH { wgpu::TextureUsages::empty() } else { wgpu::TextureUsages::TEXTURE_BINDING };
    let copied = if format == PAGE { wgpu::TextureUsages::COPY_SRC } else { wgpu::TextureUsages::empty() };
    // The samples' colours are gone when their pass ends: a card that draws in tiles (Apple's) never needs memory for them.
    let passing = samples > 1 && format != DEPTH && d.adapter_info().transient_saves_memory == Some(true);
    let passing = if passing { wgpu::TextureUsages::TRANSIENT_ATTACHMENT } else { wgpu::TextureUsages::empty() };
    d.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | read | copied | passing,
        view_formats: &[],
    })
}

/// A picture's pixels, no side longer than `largest`.
pub fn decoded(data: &[u8], largest: u32) -> Option<(Vec<u8>, (u32, u32))> {
    let (mut pixels, (mut w, mut h)) = match crate::packed::pictures::pixels(data) {
        Some(both) => both.ok()?,
        None => {
            let img = image::load_from_memory(data).ok()?.into_rgba8();
            let size = img.dimensions();
            (img.into_raw(), size)
        }
    };
    while w.max(h) > largest.max(1) {
        (pixels, w, h) = pictures::half_size(&pixels, w, h);
    }
    (w > 0 && h > 0).then_some((pixels, (w, h)))
}

fn linear_of(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// The pictures a material shows, in the order of their places on the card: the last is the ball one of its rims is coloured by.
const SHOWN: usize = 5 + RIMS;
fn shown(m: &Material) -> [Option<usize>; SHOWN] {
    let rim = |i: usize| m.laid().nth(i).and_then(|(r, _)| r.picture);
    [m.picture, m.normal_picture, m.surface_picture, m.emission_picture, rim(0), rim(1), m.laid().find_map(|(_, ball)| ball?.picture)]
}

/// Less of a thing than one sees.
const NOTHING: f32 = 0.004;

fn material_uniform(m: &Material, has: [bool; SHOWN]) -> [f32; 28 + 16 * RIMS] {
    let [picture, normal, surface, emission, tint, tint2, ball] = has.map(|b| f32::from(u8::from(b)));
    let alpha = match m.alpha {
        Alpha::Opaque => 0.0,
        Alpha::Cutout => 1.0,
        Alpha::Blend | Alpha::Soft => 2.0,
        Alpha::Add => 3.0,
        Alpha::Screen => 4.0,
        Alpha::Multiply => 5.0,
        Alpha::Twice => 6.0,
    };
    let cutoff = match m.alpha {
        Alpha::Opaque | Alpha::Cutout => m.cutoff,
        Alpha::Soft => m.cutoff.max(NOTHING),
        _ => NOTHING,
    };
    let shading = match m.shading {
        Shading::Lit => 0.0,
        Shading::Toon => 1.0,
        Shading::Flat => 2.0,
        Shading::Unlit => 3.0,
    };
    let c = m.color;
    // Pictures' rows run down, Unity's v up.
    let (st, o) = (m.tiling, m.offset);
    let mut out = [0.0; 28 + 16 * RIMS];
    out[..28].copy_from_slice(&[
        linear_of(c[0]), linear_of(c[1]), linear_of(c[2]), c[3], //
        st[0], st[1], o[0], 1.0 - st[1] - o[1], //
        cutoff, alpha, picture, shading, //
        m.metallic, m.smoothness, m.normal_scale, surface, //
        m.emission[0], m.emission[1], m.emission[2], emission, //
        m.shade[0], m.shade[1], m.shade[2], m.shade_border, //
        m.shade_blur, normal, m.laid().take(RIMS).count() as f32, m.clear,
    ]);
    for (to, ((r, by), tint)) in out[28..].as_chunks_mut::<16>().0.iter_mut().zip(m.laid().zip([tint, tint2])) {
        let on = |b: bool| f32::from(u8::from(b));
        let c: [f32; 4] = std::array::from_fn(|i| r.color[i] * by.map_or(1.0, |b| b.color[i]));
        let ball = if by.is_some_and(|b| b.picture.is_some()) { ball } else { 0.0 };
        *to = [
            c[0], c[1], c[2], c[3], //
            on(r.outward), r.power, r.begins, r.whole, //
            r.blend as u8 as f32, r.of_base, r.laid, r.glow, //
            r.light[0], r.light[1], r.light[2], on(r.smooth) + 2.0 * tint + 4.0 * ball,
        ];
    }
    out
}

/// Bright enough by itself that there is a glow round it.
fn glows(m: &Material) -> bool {
    m.emission.iter().any(|e| *e > 0.9) || m.laid().any(|(r, by)| (0..3).any(|i| r.color[i] * by.map_or(1.0, |b| b.color[i]) * r.color[3] * r.glow > 0.9))
}

/// The pictures some material of it shows, on the graphics card.
fn sent(d: &wgpu::Device, upload: &Upload, c: &Character, made: &Made, stop: &(dyn Fn() -> bool + Sync)) -> Vec<Option<wgpu::TextureView>> {
    let pictures: Vec<Mutex<Option<wgpu::TextureView>>> = c.pictures.iter().map(|_| Mutex::default()).collect();
    let mut wanted: Vec<usize> = made.used(c).flat_map(Material::pictures).filter(|i| *i < c.pictures.len()).collect();
    wanted.sort_unstable();
    wanted.dedup();
    // The largest first, so that none is waited for at the end.
    wanted.sort_by_key(|i| std::cmp::Reverse(c.pictures[*i].data.len()));
    at_once(wanted.len(), |i| {
        if stop() {
            return;
        }
        let p = &c.pictures[wanted[i]];
        let format = if p.linear { wgpu::TextureFormat::Rgba8Unorm } else { wgpu::TextureFormat::Rgba8UnormSrgb };
        let t = takes("  a picture decoded");
        let pixels = decoded(&p.data, made.largest[usize::from(p.linear)]);
        drop(t);
        let _t = takes("  a picture made smaller and sent");
        let sent = pixels.map(|(pixels, size)| upload.picture(d, "character picture", pixels, size, format));
        *pictures[wanted[i]].lock().unwrap_or_else(std::sync::PoisonError::into_inner) = sent;
    });
    pictures.into_iter().map(|p| p.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner)).collect()
}

/// Submits an avatar's copies as soon as they are there.
fn submitted(q: &wgpu::Queue) -> impl FnMut(wgpu::CommandBuffer, u64) -> bool + Send {
    move |copies, _| {
        q.submit([copies]);
        true
    }
}

/// An avatar's materials on the graphics card, which [`Stage::wear`] puts in the place of those it has.
pub struct Clothes {
    materials: Vec<wgpu::BindGroup>,
    alphas: Vec<Alpha>,
    shines: bool,
    /// How much of the graphics card the pictures take.
    bytes: u64,
}

impl Clothes {
    /// Takes a while, as [`Stage::new`] does; `stop` ends it early.
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, pipes: &Pipes, c: &Character, stop: &(dyn Fn() -> bool + Sync)) -> Option<Self> {
        let mut send = submitted(q);
        let upload = Upload::new(&mut send, stop, Some(q));
        let pictures = sent(d, &upload, c, &Made::default(), stop);
        let all = (!stop()).then(|| Self::of(d, &upload, pipes, c, &pictures));
        upload.finish();
        all
    }

    fn of(d: &wgpu::Device, upload: &Upload, pipes: &Pipes, c: &Character, pictures: &[Option<wgpu::TextureView>]) -> Self {
        let white = upload.picture(d, "character white", vec![255; 4], (1, 1), wgpu::TextureFormat::Rgba8Unorm);
        let one = |m: &Material| {
            let find = |i: Option<usize>| pictures.get(i?)?.as_ref();
            let all = shown(m).map(find);
            let uniform = upload.filled(d, "character material", bytemuck::cast_slice(&material_uniform(m, all.map(|x| x.is_some()))), wgpu::BufferUsages::UNIFORM);
            let [picture, normal, surface, emission, tint, tint2, ball] = all.map(|x| wgpu::BindingResource::TextureView(x.unwrap_or(&white)));
            bound(d, "character material", &pipes.material, &[uniform.as_entire_binding(), picture, wgpu::BindingResource::Sampler(&pipes.repeat), normal, surface, emission, tint, tint2, ball])
        };
        // (A picture and its smaller ones are a third more.)
        let seen = |v: &wgpu::TextureView| u64::from(v.texture().width()) * u64::from(v.texture().height()) * 16 / 3;
        Self { materials: c.materials.iter().map(one).collect(), alphas: c.materials.iter().map(|m| m.alpha).collect(), shines: c.materials.iter().any(glows), bytes: pictures.iter().flatten().map(seen).sum() }
    }
}

impl Stage {
    /// The avatar's buffers and pictures, and what plays it. Takes a while: on a worker. `stop` ends it early.
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, pipes: Arc<Pipes>, c: &Character, stop: &(dyn Fn() -> bool + Sync)) -> Result<Option<(Self, Player)>, Missing> {
        Self::by(d, q, pipes, c, false, &Made::default(), stop)
    }

    /// The same with less of it.
    pub fn made(d: &wgpu::Device, q: &wgpu::Queue, pipes: Arc<Pipes>, c: &Character, made: &Made, stop: &(dyn Fn() -> bool + Sync)) -> Result<Option<(Self, Player)>, Missing> {
        Self::by(d, q, pipes, c, false, made, stop)
    }

    /// The same for whoever wears it: its face can be told ([`crate::wear::FaceTold`]).
    pub fn told(d: &wgpu::Device, q: &wgpu::Queue, pipes: Arc<Pipes>, c: &Character, stop: &(dyn Fn() -> bool + Sync)) -> Result<Option<(Self, Player)>, Missing> {
        Self::by(d, q, pipes, c, true, &Made::default(), stop)
    }

    #[allow(clippy::too_many_arguments)]
    fn by(d: &wgpu::Device, q: &wgpu::Queue, pipes: Arc<Pipes>, c: &Character, told: bool, made: &Made, stop: &(dyn Fn() -> bool + Sync)) -> Result<Option<(Self, Player)>, Missing> {
        let mut send = submitted(q);
        let upload = Upload::new(&mut send, stop, Some(q));
        let stage = Self::of(d, &upload, pipes, c, told, made, stop);
        upload.finish();
        stage
    }

    fn of(d: &wgpu::Device, upload: &Upload, pipes: Arc<Pipes>, c: &Character, told: bool, made: &Made, stop: &(dyn Fn() -> bool + Sync)) -> Result<Option<(Self, Player)>, Missing> {
        use wgpu::BufferUsages as U;
        // What its materials ask for: their pictures and the pipelines are made while its corners are.
        let mut culls = [false; 3];
        made.used(c).for_each(|m| culls[cull_at(m.cull)] = true);
        let t = takes("stage: corners, pictures and pipelines");
        let all = std::thread::scope(|s| {
            s.spawn(|| {
                let _t = takes("  pipelines");
                pipes.ready(d, culls)
            });
            let pictures = s.spawn(|| sent(d, upload, c, made, stop));
            let _t = takes("  rig and corners");
            let (mut rig, skeleton) = Rig::new(c)?;
            if !told {
                rig.faces = std::mem::take(&mut rig.faces).by_itself();
            }
            let model = Model::but(c, &skeleton, &rig.faces, rig.floor, made.without)?;
            drop(_t);
            let body = {
                let _t = takes("  what cloth lies on");
                crate::cloth::Skin::new(&model, &rig, &skeleton)
            };
            Ok::<_, Missing>((rig, skeleton, model, body, pictures.join().unwrap_or_default()))
        });
        let (rig, skeleton, mut model, body, pictures) = all?;
        if stop() {
            return Ok(None);
        }
        drop(t);
        let t = takes("stage: buffers");
        let Clothes { materials, shines, bytes, .. } = Clothes::of(d, upload, &pipes, c, &pictures);
        let bones = model.binds.len();
        // (Ears that a face puts up are taller than they were made.)
        let moved = model.morphs.farthest();
        let boxes = |least: u16| {
            let mut boxes: Vec<Option<[Vec3; 2]>> = vec![None; bones];
            for v in &model.vertices {
                for (j, w) in v.joints.iter().zip(v.weights) {
                    if w > least {
                        let p = Vec3::from(v.pos);
                        let [low, high] = (v.slot as usize).checked_sub(1).map_or([p, p], |k| [p + moved[k][0], p + moved[k][1]]);
                        let r = boxes[*j as usize].get_or_insert([p, p]);
                        *r = [r[0].min(low), r[1].max(high)];
                    }
                }
            }
            boxes
        };
        let (reach, casts) = (boxes(13_000), boxes(0));
        let cut = |p: &Piece| {
            let m = &c.materials[p.material];
            let mut cut = Cut { piece: *p, eyes: [p.first, p.count], cull: cull_at(m.cull), through: false, soft: false, whole: false, seen: m.seen };
            cut.lies(m.alpha);
            cut
        };
        // (Where there is no mirror, what is there for one never shows.)
        let mut pieces: Vec<_> = model.pieces.iter().map(cut).filter(|p| told || p.seen.shows(false)).collect();
        if told {
            let head: Vec<_> = model.binds.iter().map(|(b, _)| skeleton.under(*b, rig.head_bone())).collect();
            worn::without_head(&mut model, &mut pieces, &head, d.limits().max_buffer_size / 4);
        }
        // (The headset's is made anew when it is worn next.)
        let bends = !told && bend::can(d, model.vertices.len());
        let laid = bends.then(|| std::mem::take(&mut model.laid).into());
        let vertices = upload.filled(d, "character corners", bytemuck::cast_slice(&model.vertices), if bends { U::VERTEX | U::STORAGE } else { U::VERTEX });
        let indices = upload.filled(d, "character triangles", bytemuck::cast_slice(&model.indices), U::INDEX);
        let bytes = bytes + vertices.size() + indices.size();
        let mut stage = Self::with(d, pipes, Avatar { materials, pieces, vertices, indices, reach, casts, bones, morphs: model.morphs, laid, shines, clear: c.materials.iter().any(|m| m.clear > 0.0) });
        stage.bytes = bytes;
        drop(t);
        let _t = takes("stage: player");
        let mut player = Player::new(c, Arc::new(rig), skeleton, model.binds, &crate::acts::ACTS[0]);
        player.take_skin(&model.vertices);
        player.has_body(body);
        Ok(Some((stage, player)))
    }

    /// Its materials are these from now on: of the same avatar, with other pictures.
    pub fn wear(&mut self, c: Clothes) {
        if c.materials.len() == self.materials.len() {
            (self.materials, self.shines, self.bytes) = (c.materials, c.shines, c.bytes + self.vertices.size() + self.indices.size());
            // (How one lies over what is behind it is by its picture, and a small one may say something else.)
            self.pieces.iter_mut().for_each(|p| p.lies(c.alphas[p.piece.material]));
            self.pieces.sort_by_key(|p| (crate::mesh::turn(c.alphas[p.piece.material]), p.piece.first));
        }
    }

    /// How much of the graphics card its pictures and corners take, bytes.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// It is put by: what it was drawn in goes, what it is made of stays.
    pub fn rests(&mut self) {
        (self.out, self.targets, self.roomy, self.pointed) = (None, None, [None; 2], None);
    }

    /// Another one of the same avatar, for pictures of it beside this one: what it is made of is shared, what a moment needs is its
    /// own.
    pub fn again(&self, d: &wgpu::Device) -> Self {
        let avatar = Avatar {
            materials: self.materials.clone(),
            pieces: self.pieces.clone(),
            vertices: self.vertices.clone(),
            indices: self.indices.clone(),
            reach: self.reach.clone(),
            casts: self.casts.clone(),
            bones: self.bones,
            morphs: self.morphs.clone(),
            laid: self.laid.clone(),
            shines: self.shines,
            clear: self.clear,
        };
        let mut again = Self::with(d, self.pipes.clone(), avatar);
        (again.rich, again.hidden) = (self.rich, self.hidden.clone());
        again
    }

    fn with(d: &wgpu::Device, pipes: Arc<Pipes>, a: Avatar) -> Self {
        use wgpu::BufferUsages as U;
        let globals = buffer(d, "character frame", size_of::<Globals>(), U::UNIFORM);
        let shadow = target(d, "character shadow", [SHADOW, SHADOW], 1, DEPTH).create_view(&Default::default());
        let palette = buffer(d, "character bones", a.bones * size_of::<Mat4>() * (1 + ECHOES), U::STORAGE);
        // (All zeros, as every new buffer is: nothing of it is sent.)
        let morph = buffer(d, "character face", (a.morphs.slots + 1) * 32, U::STORAGE);
        let skins = buffer(d, "character skins", size_of::<SkinU>() * (2 + ECHOES), U::STORAGE);
        let things = buffer(d, "character things", size_of::<ThingU>() * THINGS, U::STORAGE);
        let card = d.adapter_info();
        let first = [globals.as_entire_binding(), wgpu::BindingResource::Sampler(&pipes.clamp)];
        Self {
            bind: bound(d, "character frame", &pipes.globals, &[first[0].clone(), first[1].clone(), wgpu::BindingResource::TextureView(&shadow), wgpu::BindingResource::Sampler(&pipes.compare)]),
            bind_shadow: bound(d, "character shadow frame", &pipes.globals_shadow, &first),
            avatar: bound(d, "character", &pipes.avatar, &[palette.as_entire_binding(), morph.as_entire_binding(), skins.as_entire_binding()]),
            things_bind: bound(d, "character things", &pipes.things, &[things.as_entire_binding()]),
            pieces: a.pieces,
            depth_first: card.device_type == wgpu::DeviceType::IntegratedGpu && card.backend != wgpu::Backend::Metal,
            vertices: a.vertices,
            indices: a.indices,
            globals,
            palette,
            morph,
            skins,
            materials: a.materials,
            things,
            solids: vec![],
            meshes: None,
            fx: None,
            shadow,
            out: None,
            targets: None,
            reach: a.reach,
            casts: a.casts,
            bones: a.bones,
            morphs: a.morphs,
            laid: a.laid,
            shines: a.shines,
            clear: a.clear,
            bytes: 0,
            rich: Rich::default(),
            hidden: vec![],
            pointed: None,
            roomy: [None; 2],
            matrices: vec![],
            moved: vec![],
            pipes,
        }
    }

    /// The finished picture, and its size.
    pub fn picture(&self) -> Option<(&wgpu::TextureView, [u32; 2])> {
        self.out.as_ref().map(|t| (&t.shown, t.size))
    }
    /// What it is drawn with, shared by all on its device.
    pub fn pipes(&self) -> &Arc<Pipes> {
        &self.pipes
    }

    pub fn picture_texture(&self) -> Option<&wgpu::Texture> {
        self.out.as_ref().map(|t| &t.out)
    }

    /// The player's moment as the pixels of a whole page (rows from the top, colours times alpha, clear where nothing is). It waits
    /// for the graphics card: not on the interface's thread.
    pub fn taken(&mut self, d: &wgpu::Device, q: &wgpu::Queue, p: &Player, light: &Light, shot: &Shot) -> Option<Vec<u8>> {
        let [w, h] = shot.page.map(|s| s.ceil().clamp(1.0, 4096.0) as u32);
        let mut page = vec![0; (w * h * 4) as usize];
        let mut enc = d.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("character still") });
        let Some(a) = self.draw(d, q, &mut enc, p, light, shot) else { return Some(page) };
        let t = self.picture_texture()?;
        let (wide, high) = (a.width.min(t.width()), a.height.min(t.height()));
        let row = (wide * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let usage = wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ;
        let b = d.create_buffer(&wgpu::BufferDescriptor { label: Some("character still"), size: u64::from(row) * u64::from(high), usage, mapped_at_creation: false });
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None };
        enc.copy_texture_to_buffer(t.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &b, layout }, wgpu::Extent3d { width: wide, height: high, depth_or_array_layers: 1 });
        let sent = q.submit([enc.finish()]);
        b.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        d.poll(wgpu::PollType::Wait { submission_index: Some(sent), timeout: Some(std::time::Duration::from_secs(5)) }).ok()?;
        let data = b.slice(..).get_mapped_range().ok()?;
        let (x, y) = (a.x.max(0) as u32, a.y.max(0) as u32);
        let n = wide.min(w.saturating_sub(x)) as usize * 4;
        for r in 0..high.min(h.saturating_sub(y)) {
            let to = ((y + r) * w + x) as usize * 4;
            page[to..to + n].copy_from_slice(&data[(r * row) as usize..][..n]);
        }
        Some(page)
    }

    /// The picture that tells most of an animation ([`crate::acts::Still`]), `size` pixels large, of a player that is for this alone.
    pub fn still(&mut self, d: &wgpu::Device, q: &wgpu::Queue, p: &mut Player, light: &Light, size: [u32; 2]) -> Option<Vec<u8>> {
        let s = p.act().still;
        p.seek(s.at);
        let shot = Shot::of(&s, p, size);
        self.taken(d, q, p, light, &shot)
    }

    /// Where in the key light's picture anything is, in its clip space: its middle and half its size, with room for the shadow's soft
    /// edge. `r` is half of what that picture shows, metres.
    fn cast(&self, p: &Player, light_vp: Mat4, r: f32, things: &[ThingU], corners_of_meshes: &[Vec3]) -> Vec4 {
        let (skin, u) = (&p.frame.skin, p.rig.unit);
        let (mut min, mut max) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
        let mut add = |x: Vec3| {
            let at = light_vp.project_point3(x).truncate();
            (min, max) = (min.min(at), max.max(at));
        };
        if skin.opacity > 0.3 {
            for (m, b) in self.matrices.iter().zip(&self.casts) {
                b.iter().flat_map(|b| corners(*b)).for_each(|c| add(m.transform_point3(c)));
            }
        }
        for t in things.iter().filter(|t| t.color.w >= 0.7) {
            corners([Vec3::splat(-0.5), Vec3::splat(0.5)]).for_each(|c| add(t.m.transform_point3(c)));
        }
        corners_of_meshes.iter().for_each(|c| add(*c));
        // What moves it after its bones do (the face, a smear, a glitch), and the five looks each way.
        let more = (0.08 + skin.smear.length() + 0.17 * skin.glitch.clamp(0.0, 1.0)) * u / r + 10.0 / SHADOW as f32;
        let (mid, half) = ((min + max) * 0.5, (max - min) * 0.5 + more);
        if min.x > max.x { Vec4::ZERO } else { Vec4::new(mid.x, mid.y, half.x, half.y) }
    }

    /// The part of the page this moment needs, in its pixels: with the ground, and what is not the ground.
    fn needed(&self, p: &Player, s: &Sight, page: [f32; 2], quads: &[Quad], things: &[ThingU], corners_of_meshes: &[Vec3], ground: bool) -> Option<[[Vec2; 2]; 2]> {
        let around = |[min, max]: [Vec2; 2], x: Vec3| s.at(x).map_or([min, max], |a| [min.min(a), max.max(a)]);
        let mut body = [Vec2::INFINITY, Vec2::NEG_INFINITY];
        let mut add = |x: Vec3| body = around(body, x);
        if p.frame.skin.opacity > 0.002 && p.frame.skin.dissolve < 0.999 {
            for (m, r) in self.matrices.iter().zip(self.reach.iter().cycle()) {
                if let Some(r) = r {
                    corners(*r).for_each(|c| add(m.transform_point3(c)));
                }
            }
        }
        for t in things {
            corners([Vec3::splat(-0.5), Vec3::splat(0.5)]).for_each(|c| add(t.m.transform_point3(c)));
        }
        corners_of_meshes.iter().for_each(|c| add(*c));
        quads.iter().flat_map(|q| &q.1).for_each(|c| add(c.pos.into()));
        let mut whole = body;
        if ground {
            let (root, u) = (p.skel.world_pos(0), p.rig.unit);
            for (x, z) in [(-1.05, 0.0), (1.05, 0.0), (0.0, 0.7)] {
                whole = around(whole, Vec3::new(root.x + x * u, 0.0, root.z + z * u));
            }
        }
        let on_page = |[min, max]: [Vec2; 2]| [(min - 4.0).max(Vec2::ZERO), (max + 4.0).min(page.into())];
        let [min, max] = on_page(whole);
        (max.x > min.x + 1.0 && max.y > min.y + 1.0).then(|| [[min, max], on_page(body)])
    }

    /// The size for what is needed: what there is for as long as that is large enough, and not `far` too large for a while.
    fn fitting(has: Option<[u32; 2]>, need: [u32; 2], far: f32, roomy: &mut Option<f32>, time: f32) -> [u32; 2] {
        let fits = has.is_some_and(|s| s[0] >= need[0] && s[1] >= need[1]);
        let large = has.is_some_and(|s| s[0] as f32 * s[1] as f32 > far * (need[0] + 64) as f32 * (need[1] + 64) as f32);
        let since = if large { *roomy.get_or_insert(time) } else { time };
        if !large {
            *roomy = None;
        }
        // (The animation's clock goes back at times.)
        if let Some(has) = has.filter(|_| fits && (0.0..1.5).contains(&(time - since))) {
            return has;
        }
        *roomy = None;
        std::array::from_fn(|k| if fits || has.is_none() { need[k] + 48 } else { need[k].max(has.map_or(0, |s| s[k])) + 48 }.next_multiple_of(GRID))
    }

    /// The picture's place for what is needed: its size stays for as long as it is large enough, and not far too large.
    fn place(&mut self, d: &wgpu::Device, [min, max]: [Vec2; 2], page: [f32; 2], time: f32) -> Area {
        let need = [(max.x - min.x).ceil() as u32, (max.y - min.y).ceil() as u32];
        let most = [page[0].ceil().max(1.0) as u32, page[1].ceil().max(1.0) as u32];
        let has = self.out.as_ref().map(|t| t.size);
        let size = Self::fitting(has, need, 2.0, &mut self.roomy[0], time);
        if has != Some(size) {
            // (The old one's memory first.)
            self.out = None;
            let out = target(d, "character picture", size, 1, PAGE);
            self.out = Some(Picture { size, shown: out.create_view(&Default::default()), out });
        }
        let corner = |k: usize, low: f32, high: f32| {
            let c = ((low + high - size[k] as f32) * 0.5).round() as i32;
            // Inside the page where it can be.
            c.min(most[k] as i32 - size[k] as i32).max(0)
        };
        Area { x: corner(0, min.x, max.x), y: corner(1, min.y, max.y), width: size[0], height: size[1] }
    }

    /// The body's part of the picture, and its glow's. Both stay on a grid: what is worked out at a half to a thirty-second of the
    /// picture's size falls on the same places wherever they are.
    fn parts(&mut self, d: &wgpu::Device, [min, max]: [Vec2; 2], whole: Area, time: f32, glows: bool) -> [Area; 2] {
        let most = [whole.width, whole.height];
        let from = [min.x - whole.x as f32, min.y - whole.y as f32];
        let to = [max.x - whole.x as f32, max.y - whole.y as f32];
        let low: [u32; 2] = std::array::from_fn(|k| from[k].clamp(0.0, (most[k] - GRID) as f32) as u32 / GRID * GRID);
        let need: [u32; 2] = std::array::from_fn(|k| (to[k].clamp(1.0, most[k] as f32).ceil() as u32).next_multiple_of(GRID).max(low[k] + GRID) - low[k]);
        let has = self.targets.as_ref().map(|t| t.size).filter(|s| s[0] <= most[0] && s[1] <= most[1]);
        let size = Self::fitting(has, need, 1.5, &mut self.roomy[1], time);
        let size = [size[0].min(most[0]), size[1].min(most[1])];
        if self.targets.as_ref().map(|t| t.size) != Some(size) {
            self.resize(d, size);
        }
        let place = |low: [u32; 2], size: [u32; 2]| Area { x: low[0].min(most[0] - size[0]) as i32, y: low[1].min(most[1] - size[1]) as i32, width: size[0], height: size[1] };
        let part = place(low, size);
        let halo = place([part.x, part.y].map(|v| (v as u32).saturating_sub(HALO)), std::array::from_fn(|k| (size[k] + 2 * HALO).min(most[k])));
        if glows {
            self.glowing(d, [halo.width, halo.height]);
        }
        [part, halo]
    }

    fn resize(&mut self, d: &wgpu::Device, size: [u32; 2]) {
        // (The old ones' memory first.)
        self.targets = None;
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        let hdr = view(&target(d, "character light", size, 1, HDR));
        let depth = view(&target(d, "character depth", size, SAMPLES, DEPTH));
        let open = view(&target(d, "character hollows", size.map(|s| s.div_ceil(2)), 1, OPEN));
        self.targets = Some(Targets {
            size,
            msaa: view(&target(d, "character samples", size, SAMPLES, HDR)),
            depths: bound(d, "character depths", &self.pipes.depths, &[wgpu::BindingResource::TextureView(&depth)]),
            depth,
            plain: bound(d, "character picture", &self.pipes.page, &[&hdr, &hdr, &open].map(wgpu::BindingResource::TextureView)),
            open,
            hdr,
            glow: None,
        });
    }

    fn glowing(&mut self, d: &wgpu::Device, size: [u32; 2]) {
        let pipes = self.pipes.clone();
        let Some(t) = self.targets.as_mut().filter(|t| t.glow.as_ref().is_none_or(|g| g.size != size)) else { return };
        t.glow = None;
        let small = |k: u32| target(d, "character glow", size.map(|s| (s >> k).max(1)), 1, HDR).create_view(&Default::default());
        let n = 5;
        let mips: Vec<_> = (1..=n).map(small).collect();
        let ups: Vec<_> = (1..n).map(small).collect();
        let bind = |a: &wgpu::TextureView, b: &wgpu::TextureView| bound(d, "character glow", &pipes.post, &[wgpu::BindingResource::TextureView(a), wgpu::BindingResource::TextureView(b)]);
        let from = |k: usize| if k == 0 { &t.hdr } else { &mips[k - 1] };
        let down = (0..mips.len()).map(|k| bind(from(k), from(k))).collect();
        // Each is its own level and the next smaller one, spread.
        let up = (0..ups.len()).map(|k| bind(&mips[k], if k + 1 == ups.len() { &mips[k + 1] } else { &ups[k + 1] })).collect();
        let page = bound(d, "character glow", &pipes.page, &[&t.hdr, &ups[0], &t.open].map(wgpu::BindingResource::TextureView));
        t.glow = Some(Glow { size, mips, ups, down, up, page });
    }

    /// Draws the player's moment and says where on the page the picture goes; nothing where nothing shows.
    pub fn draw(&mut self, d: &wgpu::Device, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, p: &Player, light: &Light, shot: &Shot) -> Option<Area> {
        self.draw_marked(d, queue, enc, p, light, shot, |_, _| {})
    }

    /// The same draw, letting an offscreen bench put a timestamp just before each pass and one after the last.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_marked(
        &mut self, d: &wgpu::Device, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder,
        p: &Player, light: &Light, shot: &Shot, mut mark: impl FnMut(&mut wgpu::CommandEncoder, &'static str),
    ) -> Option<Area> {
        // (Not half of it: one never seen is shown once all it takes is there.)
        if self.out.is_none() && self.pipes.lacks() {
            return None;
        }
        // (The last step begins by clearing the picture shown: without it, that stays as it is.)
        self.pipes.get(d, Pipe::Page, 0)?;
        let f = &p.frame;
        let u = p.rig.unit;
        let sight = Sight::new(p, shot);

        // The body now, and its echoes.
        self.matrices.clear();
        self.matrices.extend(p.palette());
        let mut echoes: Vec<&crate::frame::Ghost> = vec![];
        for g in f.ghosts.iter().filter(|g| g.skin.opacity > 0.002 && g.ago > 0.0).take(ECHOES) {
            if let Some(m) = p.palette_at(g.ago).filter(|m| m.len() == self.bones) {
                self.matrices.extend_from_slice(m);
                echoes.push(g);
            }
        }

        // Things, the solid ones first, glass from the back.
        let mut things: Vec<&Prop> = f.props.iter().filter(|p| p.opacity > 0.003).take(THINGS).collect();
        let far = |q: &Prop| (q.on.map_or_else(|| q.pos * u, |on| p.part_at(on, 0.0).0) - sight.eye).length();
        things.sort_by(|a, b| (a.opacity < 0.999).cmp(&(b.opacity < 0.999)).then(far(b).total_cmp(&far(a))));
        let of_things: Vec<ThingU> = things
            .iter()
            .map(|q| {
                // Worn things go with their part of the body.
                let base = q.on.map_or(Mat4::from_scale(Vec3::splat(u)), |on| {
                    let (at, turn) = p.part_at(on, 0.0);
                    Mat4::from_scale_rotation_translation(Vec3::splat(u), turn, at)
                });
                ThingU { m: base * q.matrix(), color: q.color.extend(q.opacity), glow: q.glow.extend(q.lines), size: q.size.extend(q.rough), metal: Vec4::splat(q.metal) }
            })
            .collect();
        let shapes: Vec<usize> = things.iter().map(|q| self.solid(d, queue, q)).collect();

        // Things that are meshes; what the card keeps of them goes a while after the last.
        let mut at_meshes = vec![];
        if !f.meshes.is_empty() || self.meshes.is_some() {
            let m = self.meshes.get_or_insert_with(|| Meshes::new(d, queue, &self.pipes));
            at_meshes = m.gather(d, queue, &self.pipes, p, f);
            if f.meshes.is_empty() && m.is_idle() {
                self.meshes = None;
            }
        }

        // Effects: those behind, those on the ground, then the rest from the back.
        let mut e = Expand { p, u, eye: sight.eye, right: sight.right, up: sight.up, quads: vec![] };
        f.backs.iter().for_each(|b| e.back(b));
        let behind = e.quads.len();
        for x in &f.fx {
            if let Fx::Ground(m) = x {
                e.mark(m);
            }
        }
        let marks = e.quads.len();
        e.all(&f.fx);
        let flare = if self.rich.flares { flares(&f.light, &sight, shot, u, p.time) } else { vec![] };
        e.all(&flare);
        let mut quads = e.quads;
        quads[marks..].sort_by(|a, b| b.0.total_cmp(&a.0));

        let skin = &f.skin;
        let solid = skin.opacity.clamp(0.0, 1.0) * (1.0 - skin.dissolve.clamp(0.0, 1.0));
        let shows = skin.opacity > 0.002 && skin.dissolve < 0.999;
        let [need, seen] = self.needed(p, &sight, shot.page, &quads, &of_things, &at_meshes, solid > 0.02)?;
        let area = self.place(d, need, shot.page, p.time);
        // What is painted behind is under the ground's shadows: the ground is drawn with it.
        let with_ground = behind > 0;
        let glows = self.shines
            || !quads.is_empty()
            || f.flash.w > 0.0
            || skin.rim.max_element() > 0.4
            || of_things.iter().any(|t| t.glow.truncate().max_element() > 0.8)
            || self.meshes.as_ref().is_some_and(|m| m.glows);
        let [part, halo] = self.parts(d, if with_ground { need } else { seen }, area, p.time, glows);

        // Light.
        let own = &f.light;
        let turned = |yaw: f32, pitch: f32| Quat::from_rotation_y(yaw.to_radians()) * Quat::from_rotation_x(-pitch.to_radians()) * Vec3::Z;
        let kd = turned(light.key_yaw, light.key_pitch.clamp(12.0, 75.0));
        let root = p.skel.world_pos(p.rig.hips);
        let mid = Vec3::new(root.x, (root.y * 0.9).max(0.7 * u), root.z);
        let tall = p.rig.body.top.max(1.5);
        let r = 0.95 * tall * u;
        let light_vp = orthographic(-r, r, -r, r, 0.0, 8.0 * u) * look_to_mat4(mid + kd * 4.0 * u, -kd, Vec3::Y);
        let dim = 1.0 - own.dim.clamp(0.0, 1.0);
        let around = 1.0 - 0.6 * own.dim.clamp(0.0, 1.0);

        // What keeps light from the ground.
        let mut blobs = [Vec4::ZERO; 8];
        let mut axes = [Vec4::new(0.0, 1.0, 1.0, 0.0); 8];
        let mut n = 0;
        let mut blob = |at: Vec3, r: f32, k: f32, ax: Vec3, long: f32| {
            let h = (at.y / u).max(0.0);
            blobs[n] = Vec4::new(at.x, at.z, r * u * (1.0 + h * 1.6), k * solid * (-h * 6.0).exp().min(1.0));
            let a = Vec2::new(ax.x, ax.z).normalize_or(Vec2::Y);
            axes[n] = Vec4::new(a.x, a.y, long, 0.0);
            n += 1;
        };
        for k in 0..2 {
            let [ball, heel] = p.rig.sole(&p.skel, k);
            let (m, ax, foot) = ((ball + heel) * 0.5, ball - heel, p.rig.body.foot_half.max(0.05));
            blob(m, foot * 1.25, 0.62, ax, 1.9);
            blob(m, foot * 2.6, 0.26, ax, 1.4);
        }
        for (part, r, k) in [(Part::Hips, 0.26, 0.5), (Part::Chest, 0.3, 0.45), (Part::Head, 0.2, 0.4), (Part::TailTip, 0.12, 0.3)] {
            blob(p.rig.part(&p.skel, part).0 - Vec3::Y * r * 0.45 * u, r, k, Vec3::Z, 1.0);
        }

        let (w, h) = (area.width as f32, area.height as f32);
        // The page's pixels to the clip space of what the body is drawn in.
        let (pw, ph) = (part.width as f32, part.height as f32);
        let (left, top) = ((area.x + part.x) as f32, (area.y + part.y) as f32);
        let vp = Mat4::from_translation(Vec3::new(-1.0 - 2.0 * left / pw, 1.0 + 2.0 * top / ph, 0.0)) * Mat4::from_scale(Vec3::new(2.0 / pw, -2.0 / ph, 1.0)) * sight.vp;
        // It vanishes softly where the page ends and it does not.
        let soft = 28.0 * shot.tall / 700.0;
        let cut = |over: bool| if over { soft } else { 0.0 };
        let edge = Vec4::new(cut(need[0].x <= 0.0), cut(need[0].y <= 0.0), cut(need[1].x >= shot.page[0]), 0.0);
        let mut back = light.behind.map(|c| c.extend(0.0));
        back[0].w = if glows { GLOW } else { 0.0 };
        let eyes = [Part::EyeL, Part::EyeR].map(|e| p.rig.part(&p.skel, e).0);
        let eyes = (eyes[0] + eyes[1]) * 0.5;
        // What keeps light from behind away from what stands before it (a skull with its cheeks and their fur).
        let b = &p.rig.body;
        let (head, turn) = p.rig.part(&p.skel, Part::Head);
        let (chest, hips) = (p.rig.part(&p.skel, Part::UpperChest).0, p.rig.part(&p.skel, Part::Hips).0);
        let skull = head + turn * Vec3::Y * (b.eyes_up * u);
        let bulk = [skull.extend(b.head_side * 1.7), chest.extend(b.chest_front), chest.lerp(hips, 0.5).extend(b.waist_front), hips.extend(b.waist_front)];
        let bulk = bulk.map(|v| v.truncate().extend((v.w * u).max(1e-3)));
        let globals = Globals {
            vp,
            light_vp,
            cam: sight.eye.extend(p.time),
            right: sight.right.extend(0.0),
            up: sight.up.extend(0.0),
            key_dir: kd.extend(light.shadow.clamp(0.0, 1.0)),
            key: (light.key * dim).extend(light.contact.clamp(0.0, 1.0)),
            rim_l_dir: turned(-142.0, 28.0).extend(0.0),
            rim_l: (light.rim_l * around + own.rim_l).extend(0.0),
            rim_r_dir: turned(140.0, 22.0).extend(0.0),
            rim_r: (light.rim_r * around + own.rim_r).extend(0.0),
            above: (light.above * around).extend(0.0),
            around: (light.around * around + own.ground * 0.35).extend(0.0),
            below: (light.below * around + own.ground).extend(0.0),
            lamp: (own.lamp * u).extend(f32::from(own.lamp_color.max_element() > 1e-3)),
            lamp_color: own.lamp_color.extend(0.0),
            blobs,
            axes,
            size: Vec4::new(w, h, 1.0 / w, 1.0 / h),
            edge,
            flash: f.flash,
            lens: Vec4::new(sight.lens[0] - area.x as f32, sight.lens[1] - area.y as f32, sight.lens[2] * 0.5, 0.0),
            root: Vec3::new(root.x, 0.0, root.z).extend(u),
            behind: back,
            back: vp.inverse(),
            rich: Vec4::new(if self.rich.hollows { CLOSED * solid } else { 0.0 }, ROUND, DEEP, 0.0),
            face: eyes.extend(FACE * (p.rig.body.eyes - p.rig.body.shoulders).max(0.05) * u),
            bulk,
            cast: self.cast(p, light_vp, r, &of_things, &at_meshes),
            part: pixels(part),
            halo: pixels(halo),
            ground: ground_seen(&sight.vp, area, Vec3::new(root.x, 0.0, root.z), u, !with_ground),
        };
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        queue.write_buffer(&self.palette, 0, bytemuck::cast_slice(&self.matrices));
        if self.morphs.slots > 0 {
            self.morphs.fill(&p.shaped, &mut self.moved);
            queue.write_buffer(&self.morph, 32, bytemuck::cast_slice(&self.moved));
        }
        let skin_of = |s: &Skin, i: usize| SkinU {
            rim: s.rim.extend(s.gloss.clamp(0.0, 1.0)),
            fill: s.fill,
            edge: s.edge.extend(s.edge_width),
            how: Vec4::new(s.dissolve.clamp(0.0, 1.0), s.dissolve_way.clamp(-1.0, 1.0), s.opacity.clamp(0.0, 1.0), s.glitch.clamp(0.0, 1.0)),
            smear: s.smear.extend((i * self.bones) as f32),
        };
        let mut skins: Vec<SkinU> = std::iter::once(skin).chain(echoes.iter().map(|g| &g.skin)).enumerate().map(|(i, s)| skin_of(s, i)).collect();
        // What is pointed at: a light of its own over it.
        let light = Vec3::new(0.55, 0.95, 0.75);
        skins.push(skin_of(&Skin { rim: light * 0.9, fill: light.extend(0.55), opacity: 0.42 * solid, ..Skin::default() }, 0));
        queue.write_buffer(&self.skins, 0, bytemuck::cast_slice(&skins));
        if !of_things.is_empty() {
            queue.write_buffer(&self.things, 0, bytemuck::cast_slice(&of_things));
        }
        if !quads.is_empty() {
            if self.fx.as_ref().is_none_or(|x| x.2 < quads.len()) {
                let most = quads.len().next_power_of_two().max(256);
                let order: Vec<u32> = (0..most as u32).flat_map(|q| [0, 1, 2, 2, 1, 3].map(|k| q * 4 + k)).collect();
                self.fx = Some((buffer(d, "character effects", most * size_of::<[Corner; 4]>(), wgpu::BufferUsages::VERTEX), filled(d, queue, "character effects", bytemuck::cast_slice(&order), wgpu::BufferUsages::INDEX), most));
            }
            if let Some(x) = &self.fx {
                let corners: Vec<[Corner; 4]> = quads.iter().map(|q| q.1).collect();
                queue.write_buffer(&x.0, 0, bytemuck::cast_slice(&corners));
            }
        }

        let pipes = &self.pipes;
        let pipe = |p: Pipe, cull: usize| pipes.get(d, p, cull);
        let (t, shown) = (self.targets.as_ref()?, &self.out.as_ref()?.shown);
        let depth_of = |view, store| wgpu::RenderPassDepthStencilAttachment { view, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store }), stencil_ops: None };
        let entire = skin.dissolve <= 0.0;
        let body = |pass: &mut wgpu::RenderPass, kind: Option<Pipe>, which: &dyn Fn(&Cut) -> bool, i: u32| {
            pass.set_bind_group(1, &self.avatar, &[]);
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            let shown = |mesh: usize| if i as usize == skins.len() - 1 { self.pointed == Some(mesh) } else { !self.hidden.get(mesh).is_some_and(|h| *h) };
            for c in self.pieces.iter().filter(|c| which(c) && shown(c.piece.mesh)) {
                let piece = &c.piece;
                let (p, cull) = pipe_for(kind, c, entire);
                let Some(with) = pipe(p, cull) else { continue };
                pass.set_pipeline(with);
                pass.set_bind_group(2, &self.materials[piece.material], &[]);
                pass.draw_indexed(piece.first..piece.first + piece.count, 0, i..i + 1);
            }
        };
        let thing = |pass: &mut wgpu::RenderPass, k: usize| {
            let s = &self.solids[shapes[k]].1;
            pass.set_vertex_buffer(0, s.v.slice(..));
            pass.set_index_buffer(s.i.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..s.n, 0, k as u32..k as u32 + 1);
        };
        {
            mark(enc, "shadow");
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("character shadow"), depth_stencil_attachment: Some(depth_of(&self.shadow, wgpu::StoreOp::Store)), ..Default::default() });
            pass.set_bind_group(0, &self.bind_shadow, &[]);
            if skin.opacity > 0.3 {
                body(&mut pass, Some(Pipe::Shadow), &|_| true, 0);
            }
            pass.set_bind_group(1, &self.things_bind, &[]);
            for (k, q) in things.iter().enumerate().filter(|(_, q)| q.opacity >= 0.7) {
                debug_assert!(q.opacity > 0.0);
                let Some(with) = pipe(Pipe::ThingShadow, 0) else { continue };
                pass.set_pipeline(with);
                thing(&mut pass, k);
            }
            if let (Some(m), Some(with)) = (&self.meshes, self.meshes.as_ref().and_then(|_| pipe(Pipe::MeshShadow, 0))) {
                m.draw(&mut pass, with, |o| o >= 0.7);
            }
        }
        {
            mark(enc, "body");
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("character"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.msaa,
                    depth_slice: None,
                    resolve_target: Some(&t.hdr),
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Discard },
                })],
                depth_stencil_attachment: Some(depth_of(&t.depth, if self.rich.hollows { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard })),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.bind, &[]);
            let effects = |pass: &mut wgpu::RenderPass, kind: Pipe, r: std::ops::Range<usize>| {
                if let Some(x) = self.fx.as_ref().filter(|_| !r.is_empty()) {
                    let Some(with) = pipe(kind, 0) else { return };
                    pass.set_pipeline(with);
                    pass.set_vertex_buffer(0, x.0.slice(..));
                    pass.set_index_buffer(x.1.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(r.start as u32 * 6..r.end as u32 * 6, 0, 0..1);
                }
            };
            // (What only says how near it is hides what is behind it: not where what is then drawn there is missing.)
            let then = |kind: Option<Pipe>, c: &Cut| {
                let (p, cull) = pipe_for(kind, c, entire);
                pipe(p, cull).is_some()
            };
            if self.depth_first && shows && skin.opacity >= 0.999 && entire && !self.clear {
                body(&mut pass, Some(Pipe::First), &|c| c.whole && then(None, c), 0);
            }
            effects(&mut pass, Pipe::Back, 0..behind);
            if let Some(with) = with_ground.then(|| pipe(Pipe::Ground, 0)).flatten() {
                pass.set_pipeline(with);
                pass.draw(0..4, 0..1);
            }
            pass.set_bind_group(1, &self.things_bind, &[]);
            for (k, _) in things.iter().enumerate().filter(|(_, q)| q.opacity >= 0.999) {
                let Some(with) = pipe(Pipe::Thing, 0) else { continue };
                pass.set_pipeline(with);
                thing(&mut pass, k);
            }
            if let (Some(m), Some(with)) = (&self.meshes, self.meshes.as_ref().and_then(|_| pipe(Pipe::Mesh, 0))) {
                m.draw(&mut pass, with, |o| o >= 0.999);
            }
            // Echoes first, the oldest at the bottom; they hide nothing.
            let mut order: Vec<usize> = (0..echoes.len()).collect();
            order.sort_by(|a, b| echoes[*b].ago.total_cmp(&echoes[*a].ago));
            for i in order {
                body(&mut pass, Some(Pipe::Through), &|_| true, i as u32 + 1);
            }
            // (One that is clear: where it is nearest first, then only that, over what is behind it.)
            if shows && skin.opacity >= 0.999 && !self.clear {
                body(&mut pass, None, &|_| true, 0);
            } else if shows {
                body(&mut pass, Some(Pipe::DepthOnly), &|c| !c.through && then(Some(Pipe::Through), c), 0);
                body(&mut pass, Some(Pipe::Through), &|c| !c.through, 0);
                body(&mut pass, None, &|c| c.through, 0);
            }
            if shows && self.pointed.is_some() {
                body(&mut pass, Some(Pipe::Through), &|_| true, skins.len() as u32 - 1);
            }
            pass.set_bind_group(1, &self.things_bind, &[]);
            for (k, _) in things.iter().enumerate().filter(|(_, q)| q.opacity < 0.999) {
                let Some(with) = pipe(Pipe::ThingGlass, 0) else { continue };
                pass.set_pipeline(with);
                thing(&mut pass, k);
            }
            if let Some(m) = &self.meshes
                && let (Some(depth), Some(glass)) = (pipe(Pipe::MeshDepth, 0), pipe(Pipe::MeshGlass, 0))
            {
                m.draw(&mut pass, depth, |o| o < 0.999);
                m.draw(&mut pass, glass, |o| o < 0.999);
            }
            effects(&mut pass, Pipe::Fx, behind..quads.len());
        }
        let mut post = |to: &wgpu::TextureView, kind: Pipe, bind: &wgpu::BindGroup| {
            mark(enc, match kind {
                Pipe::Hollow => "hollows",
                Pipe::Bright => "bright",
                Pipe::Down => "down",
                Pipe::Up => "up",
                Pipe::Page => "page",
                _ => unreachable!(),
            });
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("character picture"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: to,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            let Some(with) = pipe(kind, 0) else { return };
            pass.set_pipeline(with);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.set_bind_group(1, bind, &[]);
            pass.draw(0..3, 0..1);
        };
        if self.rich.hollows {
            post(&t.open, Pipe::Hollow, &t.depths);
        }
        match t.glow.as_ref().filter(|_| glows) {
            Some(g) => {
                for k in 0..g.mips.len() {
                    post(&g.mips[k], if k == 0 { Pipe::Bright } else { Pipe::Down }, &g.down[k]);
                }
                for k in (0..g.ups.len()).rev() {
                    post(&g.ups[k], Pipe::Up, &g.up[k]);
                }
                post(shown, Pipe::Page, &g.page);
            }
            None => post(shown, Pipe::Page, &t.plain),
        }
        mark(enc, "end");
        Some(area)
    }

    /// The shape of a thing: made once.
    fn solid(&mut self, d: &wgpu::Device, q: &wgpu::Queue, p: &Prop) -> usize {
        let bend = if p.solid == Solid::Torus { (p.bend.clamp(0.002, 0.9) * 500.0).round() as u32 } else { 0 };
        let key = (p.solid, bend);
        if let Some(i) = self.solids.iter().position(|s| s.0 == key) {
            return i;
        }
        let (v, i) = match p.solid {
            Solid::Torus => torus(bend as f32 / 500.0),
            k => solid_mesh(k),
        };
        let shape = Shape { n: i.len() as u32, v: filled(d, q, "character thing", bytemuck::cast_slice(&v), wgpu::BufferUsages::VERTEX), i: filled(d, q, "character thing", bytemuck::cast_slice(&i), wgpu::BufferUsages::INDEX) };
        self.solids.push((key, shape));
        self.solids.len() - 1
    }
}

type Solids = (Vec<[f32; 6]>, Vec<u32>);

fn solid_mesh(k: Solid) -> Solids {
    let (mut v, mut i): Solids = (vec![], vec![]);
    let mut quad = |p: [Vec3; 4], n: [Vec3; 4]| {
        let b = v.len() as u32;
        v.extend((0..4).map(|k| [p[k].x, p[k].y, p[k].z, n[k].x, n[k].y, n[k].z]));
        // Clockwise seen from where the normal points.
        let turn = (p[2] - p[0]).cross(p[3] - p[1]).dot(n[0] + n[1] + n[2]) >= 0.0;
        i.extend(if turn { [b, b + 1, b + 2, b, b + 2, b + 3] } else { [b, b + 2, b + 1, b, b + 3, b + 2] });
    };
    if k == Solid::Box {
        for (n, a, b) in [(Vec3::X, Vec3::Y, Vec3::Z), (Vec3::Y, Vec3::X, Vec3::Z), (Vec3::Z, Vec3::X, Vec3::Y)] {
            for s in [-0.5f32, 0.5] {
                quad([n * s - a * 0.5 - b * 0.5, n * s + a * 0.5 - b * 0.5, n * s + a * 0.5 + b * 0.5, n * s - a * 0.5 + b * 0.5], [n * s * 2.0; 4]);
            }
        }
    } else if k == Solid::Sphere {
        let at = |a: usize, b: usize| {
            let (t, h) = (a as f32 / 48.0 * std::f32::consts::TAU, b as f32 / 24.0 * std::f32::consts::PI);
            Vec3::new(t.sin() * h.sin(), -h.cos(), t.cos() * h.sin())
        };
        for b in 0..24 {
            for a in 0..48 {
                let c = [at(a, b), at(a + 1, b), at(a + 1, b + 1), at(a, b + 1)];
                quad(c.map(|x| x * 0.5), c);
            }
        }
    } else {
        let round = |a: usize| {
            let t = a as f32 / 48.0 * std::f32::consts::TAU;
            Vec3::new(t.sin(), 0.0, t.cos())
        };
        let half = Vec3::Y * 0.5;
        for a in 0..48 {
            let (p, q) = (round(a), round(a + 1));
            quad([p * 0.5 - half, q * 0.5 - half, q * 0.5 + half, p * 0.5 + half], [p, q, q, p]);
            for s in [-1.0f32, 1.0] {
                quad([half * s, half * s + p * 0.5, half * s + q * 0.5, half * s], [Vec3::Y * s; 4]);
            }
        }
    }
    (v, i)
}

fn torus(bend: f32) -> Solids {
    let (mut v, mut i): Solids = (vec![], vec![]);
    let (n, m) = (96u32, 12u32);
    let turn = |a: u32, of: u32| (a as f32 / of as f32 * std::f32::consts::TAU).sin_cos();
    for a in 0..=n {
        let (s, c) = turn(a, n);
        let out = Vec3::new(s, 0.0, c);
        for b in 0..=m {
            let (s, c) = turn(b, m);
            let nn = out * c + Vec3::Y * s;
            let p = out * 0.5 * (1.0 - bend * 0.5) + nn * bend * 0.25;
            v.push([p.x, p.y, p.z, nn.x, nn.y, nn.z]);
        }
    }
    for a in 0..n {
        for b in 0..m {
            let k = a * (m + 1) + b;
            i.extend([k, k + m + 1, k + 1, k + 1, k + m + 1, k + m + 2]);
        }
    }
    // Clockwise from outside, checked on the first face.
    let at = |k: u32, o: usize| Vec3::from_slice(&v[k as usize][o..o + 3]);
    if (at(i[1], 0) - at(i[0], 0)).cross(at(i[2], 0) - at(i[0], 0)).dot(at(i[0], 3)) < 0.0 {
        i.chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
    }
    (v, i)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// None on a computer without a graphics card.
    pub(super) fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
        let i = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: if cfg!(windows) { wgpu::Backends::DX12 } else if cfg!(target_os = "macos") { wgpu::Backends::METAL } else { wgpu::Backends::VULKAN },
            flags: wgpu::InstanceFlags::default().with_env(),
            backend_options: wgpu::BackendOptions::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display: None,
        });
        let a = pollster::block_on(i.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        pollster::block_on(a.request_device(&wgpu::DeviceDescriptor { required_limits: a.limits(), ..Default::default() })).ok()
    }

    /// Refused all it is drawn with, there is no picture and no error; asked again it is still refused or it is there.
    #[test]
    fn one_refused_its_pipelines_is_seen_once_they_are_made() {
        let Some((d, q)) = device() else { return };
        let pipes = Arc::new(Pipes::new(&d));
        pipes.short.store(true, Ordering::Relaxed);
        let c = crate::made_up::character(crate::made_up::Build::DIGITIGRADE);
        let (mut stage, mut player) = Stage::new(&d, &q, pipes.clone(), &c, &|| false).unwrap().unwrap();
        player.advance(0.1);
        let shot = Shot { page: [320.0, 320.0], x: 160.0, floor: 300.0, tall: 260.0 };
        let mut seen = || stage.taken(&d, &q, &player, &Light::default(), &shot).unwrap().chunks_exact(4).filter(|p| p[3] > 0).count();
        assert_eq!(seen(), 0);
        assert!(pipes.why().is_some() && pipes.why().is_none(), "told once");
        assert!(pipes.again(&d).is_err());
        assert_eq!((seen(), pipes.came()), (0, 0));
        assert!(pipes.why().is_none(), "who heard of it asks again: it is not told anew");
        pipes.short.store(false, Ordering::Relaxed);
        pipes.again(&d).unwrap();
        assert!(!pipes.lacks() && pipes.came() > 0 && seen() > 1000);
        // One that is seen, and lacks the last step from now on: what is shown is left as it is.
        let none = Arc::new(Pipes::new(&d));
        none.short.store(true, Ordering::Relaxed);
        stage.pipes = none;
        let mut enc = d.create_command_encoder(&Default::default());
        assert!(stage.draw(&d, &q, &mut enc, &player, &Light::default(), &shot).is_none() && stage.picture().is_some());
    }

    /// No memory for a program comes with an error that something invalid was used: that is not why.
    #[test]
    fn the_cause_is_not_what_follows_from_it() {
        let internal = wgpu::Error::Internal { source: "test".into(), description: "Not enough memory resources (0x8007000E)".into() };
        let follows = wgpu::Error::Validation { source: "test".into(), description: "RenderPipeline is invalid".into() };
        assert!(matches!(cause([Some(internal), None, Some(follows)].into_iter()), Some(wgpu::Error::Internal { .. })));
    }

    /// Halved until it is no longer than asked; one that is small enough stays as it is.
    #[test]
    fn a_picture_is_no_larger_than_asked() {
        let mut png = std::io::Cursor::new(vec![]);
        image::RgbaImage::from_pixel(64, 16, image::Rgba([10, 200, 30, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let size = |largest| decoded(png.get_ref(), largest).map(|(pixels, size)| (pixels.len(), size));
        assert_eq!(size(64), Some((64 * 16 * 4, (64, 16))));
        assert_eq!(size(20), Some((16 * 4 * 4, (16, 4))));
    }

    /// Without holes and with nothing of the body gone, a piece is drawn by what never leaves a pixel out; everything else as before.
    #[test]
    fn which_pipeline_a_piece_takes() {
        let cut = |whole, through| Cut { piece: Piece { first: 0, count: 3, material: 0, mesh: 0 }, eyes: [0, 3], cull: 2, through, soft: false, whole, seen: Default::default() };
        let (opaque, holes, clear) = (cut(true, false), cut(false, false), cut(false, true));
        let all = |kind, entire| [&opaque, &holes, &clear].map(|c| pipe_for(kind, c, entire).0);
        assert_eq!(all(None, true), [Pipe::SolidWhole, Pipe::Solid, Pipe::Through]);
        assert_eq!(all(None, false), [Pipe::Solid, Pipe::Solid, Pipe::Through]);
        assert_eq!(all(Some(Pipe::Shadow), true), [Pipe::ShadowWhole, Pipe::Shadow, Pipe::Shadow]);
        assert_eq!(all(Some(Pipe::Shadow), false), [Pipe::Shadow; 3]);
        assert_eq!(all(Some(Pipe::DepthOnly), true), [Pipe::First, Pipe::DepthOnly, Pipe::DepthOnly]);
        assert_eq!(all(Some(Pipe::Through), true), [Pipe::Through; 3]);
        // (What is soft hides what is behind it, but in an echo, that hides nothing.)
        let soft = Cut { soft: true, ..clear };
        assert_eq!([pipe_for(None, &soft, true).0, pipe_for(Some(Pipe::Through), &soft, true).0], [Pipe::Soft, Pipe::Through]);
        assert_eq!((pipe_for(None, &opaque, true).1, pipe_for(Some(Pipe::Shadow), &opaque, true).1), (2, 0));
    }

    fn sight() -> Sight {
        let (eye, fwd, right, up, vp) = seen_by(&Camera::default(), 0.9, 0.0);
        let to_page = Mat4::from_translation(Vec3::new(700.0, 600.0, 0.0)) * Mat4::from_scale(Vec3::new(550.0, -550.0, 1.0));
        Sight { eye, fwd, right, up, vp: to_page * vp, lens: [700.0, 600.0, 1100.0] }
    }

    /// The finished picture finds the ground under each of its pixels as the camera sees it.
    #[test]
    fn the_ground_under_a_pixel() {
        let (s, root, area) = (sight(), Vec3::new(0.2, 0.0, -0.1), Area { x: 130, y: 40, width: 1024, height: 1120 });
        let g = ground_seen(&s.vp, area, root, 0.9, true);
        for (x, z) in [(0.0, 0.0), (1.2, 0.3), (-0.7, -1.1), (0.4, 1.2)] {
            let at = s.at(root + Vec3::new(x, 0.0, z) * 0.9).unwrap() - Vec2::new(130.0, 40.0);
            let p = g[0].truncate() * at.x + g[1].truncate() * at.y + g[2].truncate();
            assert!(p.z > 0.0 && (p.x / p.z - x).abs() < 1e-3 && (p.y / p.z - z).abs() < 1e-3, "{x} {z}: {p}");
        }
    }

    /// It stays as large as it is while that is enough, grows at once, and gets smaller only after a while.
    #[test]
    fn sizes_that_last() {
        let mut roomy = None;
        let first = Stage::fitting(None, [300, 800], 1.5, &mut roomy, 0.0);
        assert_eq!(first, [352, 864]);
        assert_eq!(Stage::fitting(Some(first), [352, 700], 1.5, &mut roomy, 0.1), first);
        assert_eq!(Stage::fitting(Some(first), [360, 700], 1.5, &mut roomy, 0.2), [416, 928]);
        let large = [1024, 1120];
        assert_eq!(Stage::fitting(Some(large), [300, 800], 1.5, &mut roomy, 1.0), large);
        assert_eq!(Stage::fitting(Some(large), [300, 800], 1.5, &mut roomy, 2.4), large);
        assert_eq!(Stage::fitting(Some(large), [300, 800], 1.5, &mut roomy, 2.6), [352, 864]);
    }
}
