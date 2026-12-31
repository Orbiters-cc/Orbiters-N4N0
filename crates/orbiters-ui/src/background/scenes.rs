//! The scenes themselves: what each draws, pass by pass, with the parameters the website gives it
//! (`CreatorBackground.jsx`). React Bits' scenes (Aero Shards, Neon Glyphs, Grainient, Gradient Waves, Pattern Waves, Gradient ASCII,
//! and the knitted fabric of Wool Stitches)
//! are Copyright (c) 2026 David Haz, MIT + Commons Clause (`assets/licenses/react-bits.txt`): part of this application,
//! never a library of their own. Window Light and the scenes of `alive.rs` are Orbiters' own.

use crate::tries::{Refusal, Tries};
use std::sync::atomic::{AtomicBool, Ordering};
use super::{made, Backdrop, Key, Media, Scene, Style, Time};
use crate::look;
use egui::Color32;
use egui_wgpu::wgpu;
use std::sync::{Arc, OnceLock};
use wgpu::util::DeviceExt;

#[path = "aero.rs"]
mod aero;
#[path = "aero1.rs"]
mod aero1;
#[path = "alive.rs"]
mod alive;
#[path = "finish.rs"]
pub(super) mod finish;
#[path = "wool.rs"]
mod wool;

const FULL: &str = include_str!("full.wgsl");
const OUT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const HALO: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

const AERO_SHARDS: &str = include_str!("aero1_shards.wgsl");
const AERO_BLOOM: &str = include_str!("aero1_bloom.wgsl");
const AERO_BLUR: &str = include_str!("aero_blur.wgsl");
const AERO_FINISH: &str = include_str!("aero1_finish.wgsl");
const NEON_POST: &str = include_str!("neon_post.wgsl");

fn full(parts: &[&str]) -> String {
    std::iter::once(FULL).chain(parts.iter().copied()).collect()
}

/// A shader by its pipeline's name, whole.
fn source(name: &str) -> String {
    let common = include_str!("ascii_common.wgsl");
    let glyphs = include_str!("ascii_glyphs.wgsl");
    match name {
        "grainient" => full(&[include_str!("grainient.wgsl")]),
        "waves" => full(&[include_str!("waves.wgsl")]),
        "leaf" => full(&[include_str!("leaf.wgsl")]),
        "pattern-field" => full(&[include_str!("pattern_field.wgsl")]),
        "pattern-mark" => full(&[include_str!("pattern_mark.wgsl")]),
        "ascii-field" => full(&[common, include_str!("ascii_field.wgsl")]),
        "ascii-halo" => full(&[common, glyphs, include_str!("ascii_halo.wgsl")]),
        "ascii-composite" => full(&[common, glyphs, include_str!("ascii_composite.wgsl")]),
        "ascii-blur" | "aero-blur" => AERO_BLUR.into(),
        "aero1-shards" => AERO_SHARDS.into(),
        "aero1-bloom" => AERO_BLOOM.into(),
        "aero1-finish" => AERO_FINISH.into(),
        "moon" => full(&[alive::HASH, alive::COMMON, include_str!("moon.wgsl")]),
        "hill" => full(&[alive::HASH, alive::COMMON, include_str!("hill.wgsl")]),
        "giant" => full(&[alive::HASH, alive::COMMON, include_str!("giant.wgsl")]),
        "koi" => full(&[alive::HASH, alive::COMMON, include_str!("koi.wgsl")]),
        "street" => full(&[alive::HASH, alive::COMMON, include_str!("street.wgsl")]),
        "dots" => full(&[alive::HASH, alive::COMMON, include_str!("dots.wgsl")]),
        "rain-mist" => full(&[finish::COMMON, include_str!("rain_mist.wgsl")]),
        "rain-glass" => full(&[alive::HASH, finish::COMMON, include_str!("rain_glass.wgsl")]),
        "before-finish" => full(&[finish::COMMON, include_str!("before_finish.wgsl")]),
        "finish-cells" => full(&[finish::COMMON, include_str!("finish_cells.wgsl")]),
        "neon-scene" => full(&[include_str!("neon_scene.wgsl")]),
        "neon-down" => [NEON_POST, include_str!("neon_down.wgsl")].concat(),
        "neon-accum" => [NEON_POST, include_str!("neon_accum.wgsl")].concat(),
        "neon-finish" => [NEON_POST, include_str!("neon_finish.wgsl")].concat(),
        _ => full(&[include_str!("composite.wgsl")]),
    }
}

/// Every shader, as it is compiled (tests).
#[cfg(test)]
pub(super) fn sources() -> Vec<(&'static str, String)> {
    [
        "composite", "grainient", "waves", "leaf", "pattern-field", "pattern-mark", "ascii-field", "ascii-halo", "ascii-composite", "aero1-shards", "aero1-bloom", "aero-blur",
        "aero1-finish", "neon-scene", "neon-down", "neon-accum", "neon-finish", "moon", "hill", "giant", "koi", "street", "dots", "rain-mist", "rain-glass", "finish-cells", "before-finish",
    ]
        .into_iter()
        .map(|n| (n, source(n)))
        .chain(aero::sources())
        .chain(wool::sources())
        .chain([
            ("glow-field", super::glow_cache::FIELD_SHADER.into()),
            ("glow-blit", super::glow_cache::BLIT_SHADER.into()),
        ])
        .collect()
}

pub(super) fn pipeline(device: &wgpu::Device, source: &str, vertex: &str, targets: &[Option<wgpu::ColorTargetState>], samples: u32) -> wgpu::RenderPipeline {
    pipeline_at(device, source, vertex, "fs_main", targets, samples)
}

fn pipeline_at(device: &wgpu::Device, source: &str, vertex: &str, entry: &str, targets: &[Option<wgpu::ColorTargetState>], samples: u32) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
        source: crate::tries::text(source.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
        layout: None,
        vertex: wgpu::VertexState { module: &module, entry_point: Some(vertex), buffers: &[], compilation_options: Default::default() },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState { count: samples.max(1), mask: !0, alpha_to_coverage_enabled: false },
        fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(entry), targets, compilation_options: Default::default() }),
        multiview_mask: None,
        cache: None,
    })
}

fn plain(format: wgpu::TextureFormat) -> Option<wgpu::ColorTargetState> {
    Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })
}

/// What the window's own pass draws with: the composite's target.
#[derive(Clone, Copy, Debug)]
pub(super) struct Onto {
    pub(super) format: wgpu::TextureFormat,
    pub(super) samples: u32,
}

/// A scene's pipelines, and the one that lays it onto the window.
pub(super) struct Made {
    made: std::collections::HashMap<&'static str, wgpu::RenderPipeline>,
    /// The GPU refused one of them (a shader its compiler would not take): the scene is never drawn, and the page shows
    /// without it rather than in a frame the GPU throws away whole (black).
    refused: bool,
}

/// The pipelines of each scene and finish, made the first time it shows: on a thread of their own, where they may take tens of
/// milliseconds (so may the pictures some scenes read), and the window goes on drawing without them meanwhile.
pub(super) struct Pipelines {
    /// With each, whether it waits for memory ([`Tries`]): the page shows without it meanwhile.
    scenes: std::collections::HashMap<Key, (Arc<OnceLock<Made>>, Arc<AtomicBool>)>,
    onto: Onto,
    tries: Tries,
    /// Off screen, where a frame is asked for a picture: made at once.
    pub(super) at_once: bool,
}

impl Pipelines {
    pub(super) fn new(onto: Onto, at_once: bool, tries: Tries) -> Self {
        Self { scenes: Default::default(), onto, tries, at_once }
    }

    /// The pipelines of `key` once they are there; `woken` when they come.
    pub(super) fn of(&mut self, device: &wgpu::Device, key: Key, woken: impl FnOnce() + Send + 'static) -> Option<Arc<OnceLock<Made>>> {
        let onto = self.onto;
        let at_once = self.at_once;
        let tries = &self.tries;
        let (made, _) = self.scenes.entry(key).or_insert_with(|| {
            let (slot, waits) = (Arc::new(OnceLock::new()), Arc::new(AtomicBool::new(false)));
            let (device, to, waiting, tries) = (device.clone(), slot.clone(), waits.clone(), tries.clone());
            let make = move || {
                let made = Made::make(&device, key, onto);
                waiting.store(made.is_err(), Ordering::Release);
                let _ = to.set(made?);
                Ok(crate::tries::done())
            };
            let first = move || {
                if let Err(refusal) = make() {
                    tries.put_off("background", refusal, make); // i18n: not shown (the log)
                }
            };
            if at_once {
                first();
            } else {
                let work = move || {
                    first();
                    woken();
                };
                // No thread to be had: the scene does not show, the page does.
                let _ = std::thread::Builder::new().name("background pipelines".into()).spawn(work); // i18n: not shown (a thread's name)
            }
            (slot, waits)
        });
        let refused = made.get().is_some_and(|m| m.refused);
        (made.get().is_some() && !refused).then(|| made.clone())
    }

    /// Whether the GPU refused `scene`'s pipelines under any finish.
    pub(super) fn any_refused(&self, scene: Scene) -> bool {
        self.scenes.iter().any(|(k, (m, _))| k.scene == scene && m.get().is_some_and(|m| m.refused))
    }

    /// Whether `key`'s pipelines do not come now: the GPU refused them, or they wait for memory.
    pub(super) fn left_out(&self, key: Key) -> bool {
        self.scenes.get(&key).is_some_and(|(m, waits)| waits.load(Ordering::Acquire) || m.get().is_some_and(|m| m.refused))
    }
}

impl Made {
    /// [`Made::build`] watched by the GPU's error scopes: whatever it refuses (as an optimizing shader compiler can refuse
    /// what an unoptimized one took) leaves the scene out; where only memory was short it is an error, and may be had later.
    pub(super) fn make(device: &wgpu::Device, key: Key, onto: Onto) -> Result<Self, Refusal> {
        crate::tries::make(device, || Self::build(device, key, onto)).or_else(|refusal| {
            if refusal.short {
                return Err(refusal);
            }
            super::note_refusal(key.scene, &refusal.said);
            Ok(Self { made: Default::default(), refused: true })
        })
    }

    /// Whether the GPU refused one of them.
    #[cfg(test)]
    pub(super) fn refused(&self) -> bool {
        self.refused
    }

    fn build(device: &wgpu::Device, key: Key, onto: Onto) -> Self {
        let scene = key.scene;
        // What the scene reads is drawn here too, not on the window's thread.
        match scene {
            Scene::WindowLight => drop(leaves()),
            Scene::GradientAscii => drop(levels()),
            Scene::NeonGlyphs => drop(neon_levels()),
            _ => {}
        }
        let mut made = std::collections::HashMap::new();
        let blend = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let laid = [Some(wgpu::ColorTargetState { format: onto.format, blend, write_mask: wgpu::ColorWrites::ALL })];
        let opaque = [Some(wgpu::ColorTargetState { format: onto.format, blend: None, write_mask: wgpu::ColorWrites::ALL })];
        let composite_src = source("composite");
        let comp_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
            source: crate::tries::text(composite_src.into()),
        });
        let written = key.style == Style::Characters;
        // (The characters are drawn as they are laid: the composite reads their atlas too.)
        let glyphs = written.then_some(wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        });
        let entries: Vec<_> = [
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
        ]
        .into_iter()
        .chain(glyphs)
        .collect();
        let comp_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("orbiters background composite"), // i18n: not shown
            entries: &entries,
        });
        let comp_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("orbiters background composite"), // i18n: not shown
            bind_group_layouts: &[Some(&comp_bgl)],
            immediate_size: 0,
        });
        let make_comp = |entry: &str, targets: &[Option<wgpu::ColorTargetState>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("orbiters background"), // i18n: not shown
                layout: Some(&comp_layout),
                vertex: wgpu::VertexState { module: &comp_module, entry_point: Some("vs_full"), buffers: &[], compilation_options: Default::default() },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState { count: onto.samples.max(1), mask: !0, alpha_to_coverage_enabled: false },
                fragment: Some(wgpu::FragmentState { module: &comp_module, entry_point: Some(entry), targets, compilation_options: Default::default() }),
                multiview_mask: None,
                cache: None,
            })
        };
        made.insert("composite", make_comp(if written { "fs_written" } else { "fs_main" }, &laid));
        made.insert("composite-opaque", make_comp(if written { "fs_written_opaque" } else { "fs_opaque" }, &opaque));
        let mut add = |name: &'static str, vertex: &str, targets: &[Option<wgpu::ColorTargetState>]| {
            made.insert(name, pipeline(device, &source(name), vertex, targets, 1));
        };
        match scene {
            Scene::None | Scene::Grainient => add("grainient", "vs_full", &[plain(OUT)]),
            Scene::GradientWaves => add("waves", "vs_full", &[plain(OUT)]),
            Scene::WindowLight => add("leaf", "vs_full", &[plain(OUT)]),
            Scene::PatternWaves => {
                add("pattern-field", "vs_full", &[plain(OUT)]);
                add("pattern-mark", "vs_full", &[plain(OUT)]);
            }
            Scene::GradientAscii => {
                add("ascii-field", "vs_full", &[plain(OUT), plain(OUT)]);
                add("ascii-halo", "vs_full", &[plain(OUT)]);
                add("ascii-blur", "vs_full", &[plain(OUT)]);
                add("ascii-composite", "vs_full", &[plain(OUT)]);
            }
            Scene::AeroShards => {
                let blend = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
                add("aero1-shards", "vs_main", &[Some(wgpu::ColorTargetState { format: OUT, blend, write_mask: wgpu::ColorWrites::ALL })]);
                add("aero1-bloom", "vs_full", &[plain(HALO)]);
                add("aero-blur", "vs_full", &[plain(HALO)]);
                add("aero1-finish", "vs_full", &[plain(OUT)]);
            }
            Scene::AeroShards2 => aero::make(device, &mut made),
            Scene::WoolStitches => wool::make(device, &mut made),
            Scene::NeonGlyphs => {
                add("neon-scene", "vs_full", &[plain(HALO)]);
                add("neon-down", "vs_full", &[plain(HALO)]);
                add("aero-blur", "vs_full", &[plain(HALO)]);
                add("neon-accum", "vs_full", &[plain(HALO)]);
                add("neon-finish", "vs_full", &[plain(OUT)]);
            }
            // The person's own picture is there already.
            Scene::Media => {}
            Scene::SheddingMoon | Scene::LanternHill | Scene::RingedGiant | Scene::KoiPond | Scene::RainOnGlass | Scene::DottedNebula => {
                if let Some(name) = alive::name(scene) {
                    add(name, "vs_full", &[plain(OUT)]);
                }
            }
        }
        finish::make(device, &mut made, key);
        Self { made, refused: false }
    }

    pub(super) fn get(&self, name: &str) -> &wgpu::RenderPipeline {
        &self.made[name]
    }
}

fn target(device: &wgpu::Device, size: [u32; 2], format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
        size: wgpu::Extent3d { width: size[0].max(1), height: size[1].max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn view(t: &wgpu::Texture) -> wgpu::TextureView {
    t.create_view(&Default::default())
}

fn uniforms(device: &wgpu::Device, floats: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
        size: (floats * 4) as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

enum Bound<'a> {
    Uniforms(&'a wgpu::Buffer),
    Texture(&'a wgpu::Texture),
    Sampler(&'a wgpu::Sampler),
}

fn bind(device: &wgpu::Device, pipeline: &wgpu::RenderPipeline, what: &[(u32, Bound)]) -> wgpu::BindGroup {
    let views: Vec<Option<wgpu::TextureView>> = what.iter().map(|(_, b)| if let Bound::Texture(t) = b { Some(view(t)) } else { None }).collect();
    let entries: Vec<wgpu::BindGroupEntry> = what
        .iter()
        .zip(&views)
        .filter_map(|((binding, b), v)| {
            let resource = match b {
                Bound::Uniforms(u) => u.as_entire_binding(),
                Bound::Texture(_) => wgpu::BindingResource::TextureView(v.as_ref()?),
                Bound::Sampler(s) => wgpu::BindingResource::Sampler(s),
            };
            Some(wgpu::BindGroupEntry { binding: *binding, resource })
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    })
}

fn pass(encoder: &mut wgpu::CommandEncoder, targets: &[&wgpu::TextureView], clear: wgpu::Color, pipeline: &wgpu::RenderPipeline, group: &wgpu::BindGroup, count: (u32, u32)) {
    let ops = wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store };
    let attachments: Vec<Option<wgpu::RenderPassColorAttachment>> =
        targets.iter().map(|v| Some(wgpu::RenderPassColorAttachment { view: v, depth_slice: None, resolve_target: None, ops })).collect();
    let mut p = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
        color_attachments: &attachments,
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    p.set_pipeline(pipeline);
    p.set_bind_group(0, group, &[]);
    p.draw(0..count.0, 0..count.1);
}

/// A full-screen triangle.
const ONCE: (u32, u32) = (3, 1);

fn rgb(c: Color32) -> [f32; 3] {
    [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0]
}

fn four([r, g, b]: [f32; 3]) -> [f32; 4] {
    [r, g, b, 1.0]
}

fn rgba(c: Color32) -> [f32; 4] {
    four(rgb(c))
}

fn mixed(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// The website's hex mixing, rounded to bytes as it rounds.
fn mixed_bytes(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// A colour in OKLab, as `gradientAsciiRenderer.js` has it.
fn lab(c: Color32) -> [f32; 4] {
    let k = look::Oklch::of(c);
    let h = k.h.to_radians();
    [k.l, k.c * h.cos(), k.c * h.sin(), 0.0]
}

/// A scene at a size, with its targets.
pub(super) struct Scenic {
    scene: Scene,
    finish: super::Finish,
    /// The size of the person's own picture it is of.
    media: Option<[usize; 2]>,
    chain: finish::Chain,
    /// The picture with fireworks before it, which the finish is made of then.
    lit: Option<finish::Lit>,
    css: [f32; 2],
    ppp: f32,
    picture_tile: bool,
    size: [u32; 2],
    output: wgpu::Texture,
    out: wgpu::TextureView,
    made: Arc<OnceLock<Made>>,
    kind: Kind,
}

enum Kind {
    /// One pass: Grainient, Gradient Waves, Window Light.
    One(One),
    Pattern(Pattern),
    Ascii(Box<Ascii>),
    Aero1(Box<aero1::Aero>),
    Aero2(Box<aero::Aero>),
    Neon(Box<Neon>),
    Wool(Box<wool::Wool>),
    Alive(alive::Alive),
    /// The person's own picture, and which of a video's is in it.
    Media(wgpu::Texture, Option<u64>),
}

struct One {
    name: &'static str,
    params: wgpu::Buffer,
    group: wgpu::BindGroup,
}

struct Pattern {
    field: wgpu::TextureView,
    cells: [u32; 2],
    origin: [f32; 2],
    pitch: f32,
    dpr: f32,
    field_params: wgpu::Buffer,
    mark_params: wgpu::Buffer,
    field_group: wgpu::BindGroup,
    mark_group: wgpu::BindGroup,
}

struct Ascii {
    params: wgpu::Buffer,
    cell: [f32; 2],
    halo_size: [u32; 2],
    field: wgpu::TextureView,
    aux: wgpu::TextureView,
    halo_a: wgpu::TextureView,
    halo_b: wgpu::TextureView,
    field_group: wgpu::BindGroup,
    halo_group: wgpu::BindGroup,
    blur_x_group: wgpu::BindGroup,
    blur_y_group: wgpu::BindGroup,
    composite_group: wgpu::BindGroup,
}

/// Pixels per point of a scene. The website's rules are the most; under them a budget of pixels: a game may share the GPU. The
/// scenes that are soft all over are drawn small and scaled up, as the website already does Window Light; those with an
/// edge to lose (dots, characters, shards) keep the screen's pixels up to a full HD's worth.
fn density(scene: Scene, css: [f32; 2], ppp: f32, picture_tile: bool) -> f32 {
    let area = (css[0] * css[1]).max(1.0);
    // Settings › Appearance tiles pass css = tile_rect * 2.4 for framing; render at native tile pixel density (~0.5x of virtual css)
    // instead of 5.8x supersampled multi-pass targets for tiny 150x100 picker cards.
    let eff_ppp = if picture_tile { (ppp * 0.5).clamp(0.45, 1.0) } else { ppp };
    let budget = |most: f32, pixels: f32| eff_ppp.min(most).min((pixels / area).sqrt());
    match scene {
        Scene::PatternWaves => budget(1.1, 0.72e6),
        Scene::GradientAscii => budget(1.05, 0.72e6).max(0.5),
        Scene::AeroShards => budget(1.1, 0.70e6),
        // Each shard's pixels trace a glass prism: crisp edges kept by analytic AA, lower pixel budget for iGPU headroom.
        Scene::AeroShards2 => budget(0.95, 0.40e6),
        // 12-layer plane-stepped glyph field with 3-level bloom.
        Scene::NeonGlyphs => budget(0.85, 0.24e6),
        // Every pixel lights a stitch with 26 reads of its height and gathers up to 40 through the lens: its picture is soft
        // (a macro lens, depth of field), so it is drawn within 0.2 Mpx and scaled up: 0.3 Mpx cost an integrated GPU (UHD 770)
        // 7.8 ms a picture, five times Neon Glyphs.
        Scene::WoolStitches => budget(0.8, 0.20e6),
        Scene::WindowLight => (0.48 * eff_ppp.min(1.5)).min((0.22e6 / area).sqrt()),
        Scene::GradientWaves => budget(0.85, 0.18e6),
        Scene::None | Scene::Grainient | Scene::Media => budget(1.0, 0.35e6),
        // One pass each; their edges (a planet's, a hill's grass, the dust) are what one looks at.
        Scene::SheddingMoon | Scene::LanternHill | Scene::RingedGiant => budget(1.1, 0.62e6),
        // Its dots are sharp, and cost only where there is gas.
        Scene::DottedNebula => budget(1.1, 0.80e6),
        // Every pixel looks through two nets of light at seven fish: soft water, drawn smaller.
        Scene::KoiPond => budget(0.9, 0.36e6),
        // Out of focus, and seen through mist.
        Scene::RainOnGlass => budget(0.4, 0.10e6),
    }
}

impl One {
    fn new(device: &wgpu::Device, pipelines: &Made, name: &'static str, floats: usize) -> Self {
        let params = uniforms(device, floats);
        let group = bind(device, pipelines.get(name), &[(0, Bound::Uniforms(&params))]);
        One { name, params, group }
    }

    fn leaf(device: &wgpu::Device, queue: &wgpu::Queue, pipelines: &Made, sampler: &wgpu::Sampler) -> Self {
        let params = uniforms(device, 20);
        let side = made::LEAVES as u32;
        let descriptor = wgpu::TextureDescriptor {
            label: Some("orbiters leaves"), // i18n: not shown (names a graphics debugger shows)
            size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OUT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        let leaves = device.create_texture_with_data(queue, &descriptor, Default::default(), leaves());
        let group = bind(device, pipelines.get("leaf"), &[(0, Bound::Uniforms(&params)), (1, Bound::Texture(&leaves)), (2, Bound::Sampler(sampler))]);
        One { name: "leaf", params, group }
    }
}

impl Pattern {
    fn new(device: &wgpu::Device, pipelines: &Made, css: [f32; 2], size: [u32; 2]) -> Self {
        let dpr = size[0] as f32 / css[0].max(1.0);
        let pitch = (9.0 * dpr).round().max(4.0);
        let cells = [((size[0] as f32 / pitch).ceil() as u32 + 1).min(4096), ((size[1] as f32 / pitch).ceil() as u32 + 2).min(4096)];
        let origin = [((size[0] as f32 - cells[0] as f32 * pitch) / 2.0).floor(), ((size[1] as f32 - cells[1] as f32 * pitch) / 2.0).floor()];
        let field = target(device, cells, OUT);
        let (field_params, mark_params) = (uniforms(device, 20), uniforms(device, 20));
        let field_group = bind(device, pipelines.get("pattern-field"), &[(0, Bound::Uniforms(&field_params))]);
        let mark_group = bind(device, pipelines.get("pattern-mark"), &[(0, Bound::Uniforms(&mark_params)), (1, Bound::Texture(&field))]);
        Pattern { field: view(&field), cells, origin, pitch, dpr, field_params, mark_params, field_group, mark_group }
    }
}

impl Ascii {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, pipelines: &Made, sampler: &wgpu::Sampler, css: [f32; 2], size: [u32; 2]) -> Self {
        let part = |n: f32| size.map(|v| ((v as f32 / n).round() as u32).max(1));
        let (quarter, halo_size) = (part(4.0), part(4.0));
        let (field, aux) = (target(device, quarter, OUT), target(device, quarter, OUT));
        let (halo_a, halo_b) = (target(device, halo_size, OUT), target(device, halo_size, OUT));
        let atlas = atlas(device, queue);
        let params = uniforms(device, 44);
        let blur = pipelines.get("ascii-blur");
        let (blur_x, blur_y) = blur_steps(device, queue, halo_size);
        let glyphs = |extra: Option<&wgpu::Texture>, name: &str| {
            let mut what = vec![(0, Bound::Uniforms(&params)), (1, Bound::Texture(&field)), (2, Bound::Texture(&aux)), (3, Bound::Texture(&atlas)), (5, Bound::Sampler(sampler))];
            if let Some(t) = extra {
                what.push((4, Bound::Texture(t)));
            }
            bind(device, pipelines.get(name), &what)
        };
        let cell_h = 16.0 * size[0] as f32 / css[0].max(1.0);
        Ascii {
            cell: [cell_h * 0.6, cell_h],
            halo_size,
            field_group: bind(device, pipelines.get("ascii-field"), &[(0, Bound::Uniforms(&params))]),
            halo_group: glyphs(None, "ascii-halo"),
            blur_x_group: bind(device, blur, &[(0, Bound::Texture(&halo_a)), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(&blur_x))]),
            blur_y_group: bind(device, blur, &[(0, Bound::Texture(&halo_b)), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(&blur_y))]),
            composite_group: glyphs(Some(&halo_a), "ascii-composite"),
            field: view(&field),
            aux: view(&aux),
            halo_a: view(&halo_a),
            halo_b: view(&halo_b),
            params,
        }
    }
}

fn blur_steps(device: &wgpu::Device, queue: &wgpu::Queue, size: [u32; 2]) -> (wgpu::Buffer, wgpu::Buffer) {
    let (x, y) = (uniforms(device, 4), uniforms(device, 4));
    queue.write_buffer(&x, 0, bytemuck::cast_slice(&[1.0 / size[0] as f32, 0.0, 0.0, 0.0]));
    queue.write_buffer(&y, 0, bytemuck::cast_slice(&[0.0, 1.0 / size[1] as f32, 0.0, 0.0]));
    (x, y)
}

impl Scenic {
    pub(super) fn fits(&self, backdrop: &Backdrop, media: Option<&Media>, css: [f32; 2], ppp: f32, picture_tile: bool, lit: bool) -> bool {
        self.lit.is_some() == lit && self.scene == backdrop.scene && self.finish == backdrop.finish && self.media == media.map(|m| m.image.size) && self.css == css && self.ppp == ppp && self.picture_tile == picture_tile
    }

    pub(super) fn output(&self) -> &wgpu::Texture {
        self.chain.output().unwrap_or(match &self.kind {
            Kind::Media(picture, _) => picture,
            _ => &self.output,
        })
    }

    /// Whether its picture is one texel a pixel of the style's.
    pub(super) fn in_pixels(&self) -> bool {
        self.finish.style == Style::Pixels
    }

    /// Whether its picture is of characters, drawn as it is laid.
    pub(super) fn in_characters(&self) -> bool {
        self.finish.style == Style::Characters
    }

    /// `None` when the pipelines are not there after all. `lit`: it may have fireworks before its finish.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue, made: Arc<OnceLock<Made>>, sampler: &wgpu::Sampler, backdrop: &Backdrop, media: Option<&Media>, css: [f32; 2], ppp: f32, picture_tile: bool, lit: bool) -> Option<Self> {
        let (scene, finish) = (backdrop.scene, backdrop.finish);
        let pipelines = made.get()?;
        let dpr = density(scene, css, ppp, picture_tile).min(finish::most_density(finish));
        let limit = device.limits().max_texture_dimension_2d.max(1);
        // (The person's own picture is not drawn: nothing is kept for it but itself.)
        let size = if scene == Scene::Media { [1, 1] } else { css.map(|v| ((v * dpr).round() as u32).clamp(1, limit)) };
        let kind = match scene {
            Scene::Grainient | Scene::None => Kind::One(One::new(device, pipelines, "grainient", 32)),
            Scene::GradientWaves => Kind::One(One::new(device, pipelines, "waves", 28)),
            Scene::WindowLight => Kind::One(One::leaf(device, queue, pipelines, sampler)),
            Scene::PatternWaves => Kind::Pattern(Pattern::new(device, pipelines, css, size)),
            Scene::GradientAscii => Kind::Ascii(Box::new(Ascii::new(device, queue, pipelines, sampler, css, size))),
            Scene::AeroShards => Kind::Aero1(Box::new(aero1::Aero::new(device, queue, pipelines, sampler, css, size))),
            Scene::AeroShards2 => Kind::Aero2(Box::new(aero::Aero::new(device, queue, pipelines, sampler, css, size))),
            Scene::NeonGlyphs => Kind::Neon(Box::new(Neon::new(device, queue, pipelines, sampler, size))),
            Scene::WoolStitches => Kind::Wool(Box::new(wool::Wool::new(device, queue, pipelines, sampler, css, size))),
            Scene::Media => Kind::Media(picture_of(device, media?.image.size), None),
            Scene::SheddingMoon | Scene::LanternHill | Scene::RingedGiant | Scene::KoiPond | Scene::RainOnGlass | Scene::DottedNebula => Kind::Alive(alive::Alive::new(device, pipelines, alive::name(scene)?)),
        };
        let output = target(device, size, OUT);
        let from = if let Kind::Media(picture, _) = &kind { picture } else { &output };
        let lit = lit.then(|| finish::Lit::new(device, sampler, finish, css, ppp, from));
        let from = lit.as_ref().map_or(from, |l| &l.picture);
        let chain = finish::Chain::new(device, pipelines, sampler, Key::from(backdrop), finish, css, ppp, picture_tile, from);
        Some(Self { scene, finish, media: media.map(|m| m.image.size), chain, lit, css, ppp, picture_tile, size, out: view(&output), output, kind, made })
    }

    /// The pipeline that lays it onto the window (blended, or fast opaque when covering the window).
    pub(super) fn composite(&self) -> Option<&wgpu::RenderPipeline> {
        self.made.get().map(|m| m.get("composite"))
    }

    pub(super) fn composite_opaque(&self) -> Option<&wgpu::RenderPipeline> {
        self.made.get().map(|m| m.get("composite-opaque"))
    }

    /// Encodes the picture of `backdrop` (or of `media`) at `time`; only what is before it when it is not `anew`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, backdrop: &Backdrop, media: Option<&Media>, time: Time, anew: bool, fire: Option<(&super::Fire, &mut super::fire::Sky)>) {
        let made = self.made.clone();
        let Some(pipelines) = made.get() else { return };
        if anew {
            self.draw_scene(queue, encoder, pipelines, backdrop, media, time);
        }
        if let Some(lit) = self.lit.as_mut() {
            lit.draw(device, queue, encoder, backdrop, fire);
        }
        let moved = if time.still { 8.0 } else { time.moved };
        self.chain.draw(queue, encoder, pipelines, backdrop, moved, &time.hand, self.lit.is_some());
    }

    fn draw_scene(&mut self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, pipelines: &Made, backdrop: &Backdrop, media: Option<&Media>, time: Time) {
        let out = &self.out;
        let size = self.size.map(|v| v as f32);
        // Scenes the website has no still frame of stand where they show themselves.
        let moved = if time.still { 8.0 } else { time.moved };
        match &mut self.kind {
            Kind::One(s) => {
                let mut buf = [[0.0f32; 4]; 8];
                let len = one(self.scene, size, backdrop, time, moved, &mut buf);
                queue.write_buffer(&s.params, 0, bytemuck::cast_slice(&buf[..len]));
                pass(encoder, &[out], wgpu::Color::TRANSPARENT, pipelines.get(s.name), &s.group, ONCE);
            }
            Kind::Pattern(s) => s.draw(queue, encoder, pipelines, out, self.css, size, backdrop, time),
            Kind::Ascii(s) => s.draw(queue, encoder, pipelines, out, size, backdrop, time),
            Kind::Aero1(s) => s.draw(queue, encoder, pipelines, out, size, backdrop, moved),
            Kind::Aero2(s) => s.draw(queue, encoder, pipelines, out, backdrop, time),
            Kind::Neon(s) => s.draw(queue, encoder, pipelines, out, self.css, backdrop, time),
            Kind::Wool(s) => s.draw(queue, encoder, pipelines, out, backdrop, time),
            Kind::Alive(s) => s.draw(queue, encoder, pipelines, out, size, backdrop, time, moved),
            Kind::Media(picture, version) => {
                if let Some(m) = media.filter(|m| *version != Some(m.version)) {
                    fill(queue, picture, &m.image);
                    *version = Some(m.version);
                }
            }
        }
    }
}

/// Room for a picture of the person's own.
fn picture_of(device: &wgpu::Device, [w, h]: [usize; 2]) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("orbiters background picture"), // i18n: not shown (names a graphics debugger shows)
        size: wgpu::Extent3d { width: (w as u32).max(1), height: (h as u32).max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: OUT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn fill(queue: &wgpu::Queue, to: &wgpu::Texture, image: &egui::ColorImage) {
    let [w, h] = image.size.map(|v| v as u32);
    if w == 0 || h == 0 || [w, h] != [to.width(), to.height()] {
        return;
    }
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: to, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        image.as_raw(),
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
}

/// The atlas of the characters' style.
pub(super) fn letters(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::Texture {
    atlas_of(device, queue, &finish::letters().levels)
}

/// The parameters of the scenes of one pass, written into `out`; returns how many `vec4f` entries were written.
fn one(scene: Scene, [w, h]: [f32; 2], backdrop: &Backdrop, time: Time, moved: f64, out: &mut [[f32; 4]; 8]) -> usize {
    let [a, b, c] = backdrop.colors.map(rgba);
    match scene {
        Scene::GradientWaves => {
            out[..7].copy_from_slice(&[[w, h, moved as f32, 30.0], [0.4, 2.5, 0.6, 0.9], [35.0, 20.0, 1.11, 1.0], [5.5, 15.0, 0.05, 0.0], a, b, c]);
            7
        }
        Scene::WindowLight => {
            // A calm moment (no gust, no bird, clear sky) to start from and for the still frame.
            let t = if time.still { 55.0 } else { (55.0 + time.moved) % 240.0 };
            let [rx, ry, rs] = made::REGION;
            out[..5].copy_from_slice(&[[w, h, t as f32, 0.0], [rx, ry, rs, 0.0], a, b, c]);
            5
        }
        _ => {
            *out = [[w, h, moved as f32, 0.0], [0.9, 0.0, 1.0, 1.7], [2.5, 50.0, 0.0, 0.05], [500.0, 2.0, 0.1, 2.0], [1.5, 1.0, 1.0, 0.9], a, b, c];
            8
        }
    }
}

impl Pattern {
    #[allow(clippy::too_many_arguments)]
    fn draw(&self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, pipelines: &Made, out: &wgpu::TextureView, css: [f32; 2], [_, h]: [f32; 2], backdrop: &Backdrop, time: Time) {
        let [a, b, c] = backdrop.colors;
        // It rises over two seconds.
        let intro = if time.still { 1.0 } else { (time.moved / 2.0).clamp(0.0, 1.0) as f32 };
        let appear = 1.0 - (1.0 - (intro / 0.75).clamp(0.0, 1.0)).powi(3);
        let rise = ((intro - 0.1) / 0.9).clamp(0.0, 1.0);
        let amp = rise * rise * (3.0 - 2.0 * rise);
        let t = if time.still { 0.0 } else { time.moved * 0.15 } as f32;
        let heading = 20.0f32.to_radians();
        let lit = 200.0f32.to_radians();
        let ink = luma(rgb(b)) < luma(rgb(a));
        let grid = [self.origin[0], self.origin[1], self.pitch, self.pitch];
        let floats: [[f32; 4]; 5] = [
            [css[0], css[1], self.dpr, appear],
            grid,
            [heading.cos(), heading.sin(), t, 520.0],
            [lit.cos() * 0.78, lit.sin() * 0.78, 0.62, amp],
            [0.95, 0.8, 1.2, if ink { 1.0 } else { 0.0 }],
        ];
        queue.write_buffer(&self.field_params, 0, bytemuck::cast_slice(&floats));
        pass(encoder, &[&self.field], wgpu::Color::TRANSPARENT, pipelines.get("pattern-field"), &self.field_group, ONCE);
        let marks: [[f32; 4]; 5] = [grid, [self.cells[0] as f32, self.cells[1] as f32, 0.95, h], rgba(b), rgba(c), rgba(a)];
        queue.write_buffer(&self.mark_params, 0, bytemuck::cast_slice(&marks));
        pass(encoder, &[out], wgpu::Color::TRANSPARENT, pipelines.get("pattern-mark"), &self.mark_group, ONCE);
    }
}

impl Ascii {
    #[allow(clippy::too_many_arguments)]
    fn draw(&self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, pipelines: &Made, out: &wgpu::TextureView, [w, h]: [f32; 2], backdrop: &Backdrop, time: Time) {
        let [a, b, c] = backdrop.colors;
        let white = Color32::WHITE;
        let light = look::luminance(a) > 0.45;
        let ramp = if light {
            [mixed_bytes(b, white, 0.55), mixed_bytes(c, white, 0.35), c, backdrop.primary]
        } else {
            [b, mixed_bytes(c, white, 0.85), mixed_bytes(c, white, 0.45), backdrop.primary]
        };
        let (t, glyph_t, intro, seed) =
            if time.still { (0.0, 0.0, 1.0, 0.0) } else { (time.moved * 0.3, time.moved * 0.6, (time.moved / 2.4).min(1.0), (time.moved * 24.0).floor() % 97.0) };
        let columns = made::CHARACTERS.chars().count() as f32;
        let [cw, ch] = self.cell;
        let floats: [[f32; 4]; 11] = [
            [w, h, t as f32, glyph_t as f32],
            [cw, ch, (w - (w / cw).ceil() * cw) / 2.0, (h - (h / ch).ceil() * ch) / 2.0],
            [columns, 1.0, columns, w / self.halo_size[0] as f32],
            [0.5, 0.5, intro as f32, seed as f32],
            [0.8, 0.85, if time.still { 0.0 } else { 0.2 }, if light { 1.0 } else { 0.0 }],
            [0.2, 0.9, 0.06, w / h.max(1.0)],
            rgba(a),
            lab(ramp[0]),
            lab(ramp[1]),
            lab(ramp[2]),
            lab(ramp[3]),
        ];
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&floats));
        let clear = wgpu::Color::TRANSPARENT;
        pass(encoder, &[&self.field, &self.aux], clear, pipelines.get("ascii-field"), &self.field_group, ONCE);
        pass(encoder, &[&self.halo_a], clear, pipelines.get("ascii-halo"), &self.halo_group, ONCE);
        pass(encoder, &[&self.halo_b], clear, pipelines.get("ascii-blur"), &self.blur_x_group, ONCE);
        pass(encoder, &[&self.halo_a], clear, pipelines.get("ascii-blur"), &self.blur_y_group, ONCE);
        pass(encoder, &[out], clear, pipelines.get("ascii-composite"), &self.composite_group, ONCE);
    }
}

/// Neon Glyphs: its scene, the six levels of its bloom, the two pictures its trails go between, and where the last draw
/// left them.
struct Neon {
    params: wgpu::Buffer,
    accum: wgpu::Buffer,
    finish: wgpu::Buffer,
    scene: wgpu::TextureView,
    scene_group: wgpu::BindGroup,
    /// Per level: its blurred output (`a`), horizontal scratch (`b`), fused down+blur_x, and blur_y.
    levels: Vec<NeonLevel>,
    trail: [wgpu::TextureView; 2],
    /// The accumulation reading picture 0 or 1 (and writing the other), and the finish reading picture 1 or 0.
    accum_groups: [wgpu::BindGroup; 2],
    finish_groups: [wgpu::BindGroup; 2],
    flip: usize,
    /// When it was last drawn (its time), or none: then the next draw starts afresh.
    last: Option<f64>,
    /// The scene's size in pixels (its trails' and its output's).
    size: [f32; 2],
}

struct NeonLevel {
    a: wgpu::TextureView,
    b: wgpu::TextureView,
    down_x: wgpu::BindGroup,
    blur_y: wgpu::BindGroup,
}

/// Neon Glyphs' look: react-bits' default, as reactbits.dev shows it (`NeonGlyphs.jsx`, its demo's `LOOK`).
mod neon {
    pub const LEVELS: usize = 3;
    pub const CELL: f32 = 16.0;
    pub const DEPTH: f32 = 12.0;
    pub const TILT: f32 = 25.0;
    pub const PERSPECTIVE: f32 = 60.0;
    pub const SWAY: f32 = 0.5;
    pub const SPEED: f64 = 0.15;
    pub const DENSITY: f32 = 0.1;
    pub const TRAILS: f64 = 0.25;
    pub const GLOW: f32 = 0.75;
    pub const FLICKER: f32 = 0.5;
    pub const SCRAMBLE: f64 = 0.5;
    pub const FADE: f32 = 0.75;
    pub const ABERRATION: f32 = 0.5;
    pub const INTRO: f64 = 2.4;
}

/// The plane's axes for a tilt (pitch), a turn (yaw) and a rotation (roll), in degrees (`planeBasis`).
fn plane_basis(tilt: f32, turn: f32, rotation: f32) -> [[f32; 3]; 3] {
    let (a, b, c) = (tilt.to_radians(), turn.to_radians(), rotation.to_radians());
    let roll = |v: [f32; 3]| [v[0] * c.cos() - v[1] * c.sin(), v[0] * c.sin() + v[1] * c.cos(), v[2]];
    let pitch = |v: [f32; 3]| [v[0], v[1] * a.cos() + v[2] * a.sin(), -v[1] * a.sin() + v[2] * a.cos()];
    let yaw = |v: [f32; 3]| [v[0] * b.cos() + v[2] * b.sin(), v[1], -v[0] * b.sin() + v[2] * b.cos()];
    let apply = |v: [f32; 3]| yaw(pitch(roll(v)));
    [apply([1.0, 0.0, 0.0]), apply([0.0, 1.0, 0.0]), apply([0.0, 0.0, 1.0])]
}

/// Neon Glyphs' five colours from a backdrop's glyph and accent colours, as the website makes them (`neonGlyphsLook.js`):
/// react-bits' own alternate a light cyan, a pink, a cyan, a deeper pink and a blue; these the two, lighter, deeper, bluer.
fn neon_colors(backdrop: &Backdrop) -> [[f32; 3]; 5] {
    let [_, b, c] = backdrop.colors.map(rgb);
    let blue = rgb(Color32::from_rgb(0x4a, 0x86, 0xe8));
    [mixed(b, [1.0; 3], 0.4), c, b, mixed(c, [0.0; 3], 0.12), mixed(b, blue, 0.5)]
}

impl Neon {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, pipelines: &Made, sampler: &wgpu::Sampler, size: [u32; 2]) -> Self {
        let params = uniforms(device, 4 * 12);
        let (accum, finish) = (uniforms(device, 4), uniforms(device, 8));
        let atlas = atlas_of(device, queue, neon_levels());
        let scene = target(device, size, HALO);
        let scene_group = bind(device, pipelines.get("neon-scene"), &[(0, Bound::Uniforms(&params)), (1, Bound::Texture(&atlas)), (2, Bound::Sampler(sampler))]);
        let blur = pipelines.get("aero-blur");
        let mut textures: Vec<(wgpu::Texture, wgpu::Texture)> = Vec::new();
        let mut levels = Vec::new();
        let mut at = size;
        for i in 0..neon::LEVELS {
            at = at.map(|v| (v / 2).max(1));
            let (a, b) = (target(device, at, HALO), target(device, at, HALO));
            let from = if i == 0 { &scene } else { &textures[i - 1].0 };
            let (bx, by) = blur_steps(device, queue, at);
            let down_x = bind(device, pipelines.get("neon-down"), &[(0, Bound::Texture(from)), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(&bx))]);
            let blur_y = bind(device, blur, &[(0, Bound::Texture(&b)), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(&by))]);
            levels.push(NeonLevel { a: view(&a), b: view(&b), down_x, blur_y });
            textures.push((a, b));
        }
        let trail = [target(device, size, HALO), target(device, size, HALO)];
        let accum_group = |read: usize| {
            bind(
                device,
                pipelines.get("neon-accum"),
                &[
                    (0, Bound::Texture(&scene)),
                    (1, Bound::Texture(&textures[0].0)),
                    (2, Bound::Texture(&textures[1].0)),
                    (3, Bound::Texture(&textures[2].0)),
                    (4, Bound::Texture(&trail[read])),
                    (5, Bound::Sampler(sampler)),
                    (6, Bound::Uniforms(&accum)),
                ],
            )
        };
        let finish_group = |read: usize| bind(device, pipelines.get("neon-finish"), &[(0, Bound::Texture(&trail[read])), (1, Bound::Sampler(sampler)), (2, Bound::Uniforms(&finish))]);
        Neon {
            accum_groups: [accum_group(0), accum_group(1)],
            finish_groups: [finish_group(1), finish_group(0)],
            trail: [view(&trail[0]), view(&trail[1])],
            scene: view(&scene),
            scene_group,
            levels,
            params,
            accum,
            finish,
            flip: 0,
            last: None,
            size: size.map(|v| v as f32),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, pipelines: &Made, out: &wgpu::TextureView, css: [f32; 2], backdrop: &Backdrop, time: Time) {
        // Scenes the website has no still frame of stand where they show themselves.
        let moved = if time.still { 8.0 } else { time.moved };
        let clock = moved as f32;
        let tilt = neon::TILT + neon::SWAY * 4.0 * (clock * 0.17 + 1.1).sin();
        let turn = neon::SWAY * 9.0 * (clock * 0.11).sin();
        let [bu, bv, bn] = plane_basis(tilt, turn, 0.0);
        let focal = 1.0 / (neon::PERSPECTIVE.to_radians() / 2.0).tan();
        let intro = if time.still { neon::INTRO } else { moved.min(neon::INTRO) };
        let columns = made::NEON_COLUMNS as f32;
        let count = made::NEON_CHARACTERS.chars().count() as f32;
        let colors = neon_colors(backdrop);
        let size = self.size;
        let mut floats: [[f32; 4]; 12] = [[0.0; 4]; 12];
        floats[0] = [size[0], size[1], neon::CELL / css[1].max(1.0), focal];
        floats[1] = [bu[0], bu[1], bu[2], neon::DEPTH];
        floats[2] = [bv[0], bv[1], bv[2], (moved * neon::SPEED) as f32];
        floats[3] = [bn[0], bn[1], bn[2], (moved * neon::SCRAMBLE) as f32];
        floats[4] = [neon::DENSITY, neon::FLICKER * 0.07, 1.0, 0.0];
        floats[5] = [columns, (count / columns).ceil(), count, intro as f32];
        floats[6] = [colors.len() as f32, 1.5 * css[1].max(1.0) / size[1].max(1.0), 0.0, 0.0];
        for i in 0..5 {
            floats[7 + i] = four(colors[i]);
        }
        queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&floats));
        // The trails: what was drawn before fades out over react-bits' time; a fresh start (or the still frame) has none.
        let dt = self.last.map(|l| moved - l).filter(|d| *d > 0.0 && !time.still);
        self.last = Some(moved);
        let blend = match dt {
            Some(dt) => 1.0 - (-(dt.max(1.0 / 240.0)) / (neon::TRAILS * 0.15)).exp(),
            None => 1.0,
        };
        queue.write_buffer(&self.accum, 0, bytemuck::cast_slice(&[neon::GLOW * 1.8, blend as f32, 0.0, 0.0]));
        let [a, ..] = backdrop.colors.map(rgb);
        queue.write_buffer(&self.finish, 0, bytemuck::cast_slice(&[[size[0], size[1], neon::FADE, neon::ABERRATION], four(a)]));

        let black = wgpu::Color::BLACK;
        pass(encoder, &[&self.scene], black, pipelines.get("neon-scene"), &self.scene_group, ONCE);
        for level in &self.levels {
            pass(encoder, &[&level.b], black, pipelines.get("neon-down"), &level.down_x, ONCE);
            pass(encoder, &[&level.a], black, pipelines.get("aero-blur"), &level.blur_y, ONCE);
        }
        let read = self.flip;
        pass(encoder, &[&self.trail[1 - read]], black, pipelines.get("neon-accum"), &self.accum_groups[read], ONCE);
        pass(encoder, &[out], black, pipelines.get("neon-finish"), &self.finish_groups[read], ONCE);
        self.flip = 1 - read;
    }
}

/// The foliage, painted once per process.
fn leaves() -> &'static [u8] {
    static LEAVES: OnceLock<Vec<u8>> = OnceLock::new();
    LEAVES.get_or_init(made::leaves)
}

/// The characters, drawn once per process.
fn levels() -> &'static [(usize, usize, Vec<u8>)] {
    static LEVELS: OnceLock<Vec<(usize, usize, Vec<u8>)>> = OnceLock::new();
    LEVELS.get_or_init(made::glyphs)
}

/// Neon Glyphs' characters, drawn once per process.
fn neon_levels() -> &'static [(usize, usize, Vec<u8>)] {
    static LEVELS: OnceLock<Vec<(usize, usize, Vec<u8>)>> = OnceLock::new();
    LEVELS.get_or_init(made::neon_glyphs)
}

fn atlas(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::Texture {
    atlas_of(device, queue, levels())
}

fn atlas_of(device: &wgpu::Device, queue: &wgpu::Queue, levels: &[(usize, usize, Vec<u8>)]) -> wgpu::Texture {
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("orbiters glyphs"), // i18n: not shown (names a graphics debugger shows)
        size: wgpu::Extent3d { width: levels[0].0 as u32, height: levels[0].1 as u32, depth_or_array_layers: 1 },
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (i, (w, h, bytes)) in levels.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &t, mip_level: i as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(*w as u32), rows_per_image: Some(*h as u32) },
            wgpu::Extent3d { width: *w as u32, height: *h as u32, depth_or_array_layers: 1 },
        );
    }
    t
}
