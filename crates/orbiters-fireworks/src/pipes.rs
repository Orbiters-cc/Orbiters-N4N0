//! The programs on the graphics card, and one picture drawn with them.
use crate::variant::has;
use crate::words::{HIGH, RANGE, WIDE};
use crate::{shapes, Words, Eye, Kind, Moment, Morph, Targets, Tile, Variant, MAX_ORBS, MAX_TILES};
use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;
use std::future::Future;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::num::NonZeroU64;
use std::sync::{Arc, Mutex};

const BASE: &str = include_str!("base.wgsl");
const DEFAULTS: &str = include_str!("defaults.wgsl");
const WORK: &str = include_str!("work.wgsl");
const DRAW: &str = include_str!("draw.wgsl");
const FINISH: &str = include_str!("finish.wgsl");
const COMPOSE: &str = include_str!("compose.wgsl");
const WORDS: &str = include_str!("words.wgsl");
const WORDS_DEFAULTS: &str = include_str!("words_defaults.wgsl");
const WORDS_DRAW: &str = include_str!("words_draw.wgsl");
const LIGHT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Bytes of a spark, a puff and a lamp in the card's memory, and between two uniforms of one buffer.
const SPARK: u64 = 48;
const PUFF: u64 = 48;
const LAMP: u64 = 32;
const STEP: u64 = 256;
const EYES: usize = 2;
const PARTS: usize = 2;
/// Units of a closing's world to a metre.
pub const PER_METRE: f32 = 20.0;
/// Passes of the spilt light for an eye.
const SPILLS: usize = 7;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Scene {
    t: f32,
    secs: f32,
    orbs: f32,
    tiles: f32,
    eye: [f32; 3],
    edge: f32,
    ahead: [f32; 3],
    seed: u32,
    right: [f32; 3],
    calm: f32,
    day: f32,
    share: f32,
    count: u32,
    puffs: u32,
    tones: [[f32; 4]; 3],
    wash: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct EyeData {
    at: [f32; 3],
    per: f32,
    right: [f32; 3],
    left: f32,
    up: [f32; 3],
    low: f32,
    ahead: [f32; 3],
    pad: f32,
    rect: [f32; 4],
    over: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PassData {
    to: [f32; 4],
    from: [f32; 4],
    over: [f32; 4],
    how: [f32; 4],
}

impl Show {
    /// What was worked out of the last moment drawn, for measuring it: the sparks (48 bytes each: x, y, z and the radius first, in the world's
    /// units), and the counts, of which the second is how many there are.
    pub fn worked_out(&self) -> [&wgpu::Buffer; 2] {
        [&self.sparks, &self.args]
    }
}

type Render = Arc<wgpu::RenderPipeline>;
type Compute = Arc<wgpu::ComputePipeline>;

#[derive(Clone)]
enum Made {
    Render(Render),
    Compute(Compute),
}

/// A kind of target fireworks are laid on: its format (one that is not sRGB is given the screen's own values) and its samples a pixel.
pub type Onto = (wgpu::TextureFormat, u32);

/// A moment that was worked out, to be laid onto a target ([`Engine::lay`]) as often as it is wanted there.
#[derive(Clone)]
pub struct Ready {
    scene: wgpu::BindGroup,
    compose: wgpu::BindGroup,
}

/// A message in the card's memory, for any thanks message that is shown.
#[derive(Clone)]
pub struct Written {
    data: wgpu::Buffer,
    letters: wgpu::TextureView,
}

/// What all fireworks share. Cheap to keep; [`Engine::make`] may be called on any thread.
pub struct Engine {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    onto: Vec<Onto>,
    scene: wgpu::BindGroupLayout,
    /// The same with a message in it.
    said: wgpu::BindGroupLayout,
    work: wgpu::BindGroupLayout,
    draw: wgpu::BindGroupLayout,
    compose: wgpu::BindGroupLayout,
    finish: wgpu::BindGroupLayout,
    down: [Render; 3],
    points: wgpu::Buffer,
    smooth: wgpu::Sampler,
    plain: wgpu::TextureView,
    made: Mutex<HashMap<u64, Made>>,
}

/// One firework, ready to be drawn.
pub struct Show {
    pub variant: Variant,
    work: [Compute; 3],
    /// Of a message: what works out the sparks its text is made of, and the others.
    own_work: Option<[Compute; 2]>,
    spark: Render,
    puff: Render,
    breath: Option<Render>,
    tile: Option<Render>,
    /// For each of the engine's kinds of target: what lays it there, and what lights what it is laid over.
    compose: Vec<(Render, Option<Render>)>,
    scene: wgpu::Buffer,
    tiles: wgpu::Buffer,
    eyes: wgpu::Buffer,
    passes: wgpu::Buffer,
    sparks: wgpu::Buffer,
    puffs: wgpu::Buffer,
    lamps: wgpu::Buffer,
    args: wgpu::Buffer,
}

fn entry(binding: u32, stages: wgpu::ShaderStages, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: stages, ty, count: None }
}
fn uniform(size: Option<u64>) -> wgpu::BindingType {
    wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: size.is_some(), min_binding_size: size.and_then(NonZeroU64::new) }
}
fn storage(read_only: bool) -> wgpu::BindingType {
    wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None }
}
const PICTURE: wgpu::BindingType = wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false };
const SAMPLER: wgpu::BindingType = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
const ADDED: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
    alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
};

/// What is there already, brighter by as much as is drawn: a burst lights the background round it.
const LIT: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Dst, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
    alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
};


/// The whole text of a program: the constants of a variant, the base, the defaults it does not replace, its own, and `stage` round them.
fn text(stage: &str, v: Option<&Variant>, encode: bool) -> String {
    let mut out = String::new();
    let own = v.map_or("", |v| v.text.as_str());
    let (closing, every, sparks, puffs, trail, dust, morph, spill, solid) = v.map_or((true, 8.0, 0, 0, 0, 0, Morph::Melt, 0.5, false), |v| {
        (v.kind == Kind::Closing, v.every, v.sparks, v.puffs, v.trail, v.dust, v.morph, v.spill, v.solid)
    });
    let morph = match morph {
        Morph::Melt => 0,
        Morph::Crumble => 1,
        Morph::Burn => 2,
    };
    let thanks = v.is_some_and(|v| v.kind == Kind::Thanks);
    let (m, near) = if closing || thanks { (PER_METRE, 0.31 * PER_METRE) } else { (1.0, 1.0) };
    out.push_str(&format!(
        "const CLOSING = {closing};\nconst EVERY = {every:?};\nconst SPARKS = {sparks}u;\nconst PUFFS = {puffs}u;\nconst TRAIL = {trail}u;\nconst DUST = {dust}u;\nconst MORPH = {morph};\nconst SPILL = {spill:?};\nconst SOLID = {solid};\nconst ENCODE = {encode};\nconst M = {m:?};\nconst NEAR = {near:?};\n"
    ));
    let (extra, [a, b], [c, d]) = v.map_or((0, [0.0; 2], [0.0; 2]), |v| (v.extra, v.word, v.lines));
    out.push_str(&format!("const THANKS = {thanks};\nconst EXTRA = {extra}u;\nconst TIMES = vec4f({a:?}, {b:?}, {c:?}, {d:?});\nconst SHEET = vec2f({WIDE:?}, {HIGH:?});\nconst RANGE = {RANGE:?};\n"));
    out.push_str(&BASE);
    if thanks {
        out.push_str(&WORDS);
    }
    let stage = if thanks {
        let drawing = WORDS_DRAW;
        let put = [
            ("//INK//", &*drawing),
            ("//PIECE//", "@location(5) @interpolate(flat) piece: vec4f,"),
            ("//CORNER//", "if (shape == INK) { return ink_corner(s, corner); }"),
            ("//LETTER//", "if (v.shape == INK) { return ink_piece(v); }"),
        ];
        &put.iter().fold(stage.to_string(), |s, (mark, with)| s.replace(mark, with))
    } else {
        stage
    };
    let (before, after) = stage.split_once("//VARIANT//").expect("a place for the variant");
    out.push_str(before);
    // A message's own defaults come before the usual ones; of each name only the first is taken.
    let first = if thanks { WORDS_DEFAULTS } else { "".into() };
    let mut there: Vec<&str> = Vec::new();
    let usual = DEFAULTS;
    for line in first.split("\nfn ").skip(1).chain(usual.split("\nfn ").skip(1)) {
        let name = line.split('(').next().unwrap_or_default();
        if !has(own, name) && !there.contains(&name) {
            there.push(name);
            out.push_str("fn ");
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str(own);
    out.push_str(after);
    out
}

/// What programs no variant writes anything of are made for: one for all of its kind.
fn common_of(v: &Variant) -> Variant {
    Variant { text: String::new(), every: 8.0, extra: 0, word: [0.0; 2], lines: [0.0; 2], sparks: if v.kind == Kind::Thanks { v.sparks } else { 0 }, puffs: 0, trail: 0, dust: 0, morph: Morph::Melt, solid: false, spill: v.spill, ..v.clone() }
}

/// A place in a world so many times as large round `eye`.
fn larger(p: [f32; 3], eye: [f32; 3], by: f32) -> [f32; 3] {
    [0, 1, 2].map(|k| eye[k] + (p[k] - eye[k]) * by)
}

impl Tile {
    fn larger(&self, eye: [f32; 3], by: f32) -> Self {
        Self { at: larger(self.at, eye, by), wide: self.wide * by, high: self.high * by, round: self.round * by, ..*self }
    }
}

/// The line of a variant's own file an error is in, for one that writes it.
fn said(e: &wgpu::Error, whole: &str, v: &Variant) -> String {
    let start = whole.find(v.text.as_str()).map_or(0, |at| whole[..at].lines().count());
    let e = format!("{e}{}", std::error::Error::source(e).map(|s| format!("\n{s}")).unwrap_or_default());
    let mut out = format!("{}: ", v.id);
    let mut rest = e.as_str();
    // `wgsl:123:4` counts the whole program's lines.
    while let Some(at) = rest.find("wgsl:") {
        let (before, after) = rest.split_at(at + 5);
        out.push_str(before);
        let n: String = after.chars().take_while(char::is_ascii_digit).collect();
        match n.parse::<usize>() {
            Ok(k) if k > start && k <= start + v.text.lines().count() + 1 => out.push_str(&format!("{} of its file (all in all ", k - start)),
            _ => {}
        }
        out.push_str(&n);
        rest = &after[n.len()..];
    }
    out + rest
}

impl Engine {
    /// `onto`: every kind of target its fireworks will be laid on.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, onto: &[Onto]) -> Self {
        use wgpu::ShaderStages as At;
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries });
        let all = At::COMPUTE | At::VERTEX_FRAGMENT;
        let scene = layout("fireworks scene", &[entry(0, all, uniform(None)), entry(1, all, storage(true)), entry(2, all, storage(true))]);
        let said = layout("fireworks message", &[entry(0, all, uniform(None)), entry(1, all, storage(true)), entry(2, all, storage(true)), entry(3, all, storage(true)), entry(4, all, PICTURE), entry(5, all, SAMPLER)]);
        let work = layout("fireworks work", &[0, 1, 2, 3, 4].map(|n| entry(n, At::COMPUTE, if n < 4 { storage(false) } else { PICTURE })));
        let eye = uniform(Some(size_of::<EyeData>() as u64));
        let draw = layout("fireworks draw", &[entry(0, At::VERTEX_FRAGMENT, eye), entry(1, At::VERTEX, storage(true)), entry(2, At::VERTEX, storage(true)), entry(3, At::VERTEX_FRAGMENT, storage(true)), entry(4, At::FRAGMENT, PICTURE), entry(5, At::FRAGMENT, SAMPLER)]);
        let compose = layout("fireworks compose", &[entry(0, At::VERTEX_FRAGMENT, eye), entry(1, At::FRAGMENT, PICTURE), entry(2, At::FRAGMENT, PICTURE), entry(3, At::FRAGMENT, PICTURE), entry(4, At::FRAGMENT, SAMPLER), entry(5, At::FRAGMENT, PICTURE)]);
        let finish = layout("fireworks finish", &[entry(0, At::FRAGMENT, uniform(Some(size_of::<PassData>() as u64))), entry(1, At::FRAGMENT, PICTURE), entry(2, At::FRAGMENT, PICTURE), entry(3, At::FRAGMENT, SAMPLER)]);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("fireworks finish"), source: wgpu::ShaderSource::Wgsl(FINISH.into()) });
        let layouts = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&finish)], immediate_size: 0 });
        let down = [("fs_quarter", None), ("fs_down", None), ("fs_up", Some(ADDED))].map(|(fs, blend)| Arc::new(pipeline(device, &layouts, &module, "vs", fs, (LIGHT, 1), blend, false)));
        let points = shapes::points();
        let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some("fireworks shapes"), size: size_of_val(&points[..]) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&points));
        let plain = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            device: device.clone(),
            queue: queue.clone(),
            onto: onto.to_vec(),
            scene,
            said,
            work,
            draw,
            compose,
            finish,
            down,
            points: buffer,
            smooth: device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() }),
            plain: plain.create_view(&Default::default()),
            made: Mutex::default(),
        }
    }

    /// One of the programs, made once for all variants that have the same.
    fn cached(&self, whole: &str, name: &str, make: impl FnOnce() -> Made) -> Made {
        let mut h = DefaultHasher::new();
        (whole, name).hash(&mut h);
        let key = h.finish();
        if let Some(m) = self.made.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return m.clone();
        }
        let m = make();
        self.made.lock().unwrap_or_else(|e| e.into_inner()).insert(key, m.clone());
        m
    }

    /// Lets go of the programs made so far: some of them may be ones the graphics card refused.
    pub fn forget(&self) {
        self.made.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Makes one ready: some tenths of a second to some seconds, while its programs are made. An error names the line of its file.
    pub fn make(&self, v: &Variant) -> Result<Show, String> {
        let d = &self.device;
        let module = |whole: &str| d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(&v.id), source: wgpu::ShaderSource::Wgsl(whole.to_string().into()) });
        let layout = |second: &wgpu::BindGroupLayout| d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(if v.kind == Kind::Thanks { &self.said } else { &self.scene }), Some(second)], immediate_size: 0 });
        let work_text = text(&WORK, Some(v), false);
        let work_module = std::sync::OnceLock::new();
        let work_layout = layout(&self.work);
        let one = |name: &str| {
            // (An error scope is a thread's own.)
            let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
            let made = self.cached(&work_text, name, || {
                let module = work_module.get_or_init(|| module(&work_text));
                Made::Compute(Arc::new(d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(name), layout: Some(&work_layout), module, entry_point: Some(name), compilation_options: Default::default(), cache: None })))
            });
            if let Some(e) = pollster_lite(scope.pop()) {
                self.made.lock().unwrap_or_else(|e| e.into_inner()).clear();
                return Err(said(&e, &work_text, v));
            }
            let Made::Compute(p) = made else { unreachable!() };
            Ok(p)
        };
        let work = [one("work_lamps")?, one("work_sparks")?, one("work_puffs")?];
        // The two large ones of a message are made side by side.
        let own_work = if v.kind == Kind::Thanks {
            let (text, extra) = std::thread::scope(|s| {
                let extra = s.spawn(|| one("work_extra"));
                (one("work_text"), extra.join().unwrap_or_else(|_| Err(format!("{}: its extra sparks cannot be made", v.id))))
            });
            Some([text?, extra?])
        } else {
            None
        };
        let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
        let own = text(&DRAW, Some(v), false);
        let common = text(&DRAW, Some(&common_of(v)), false);
        let draw_layout = layout(&self.draw);
        let render = |own_one: bool, name: &str, vs: &str, fs: &str, blend, strip| {
            let whole = if own_one { &own } else { &common };
            let made = self.cached(whole, name, || Made::Render(Arc::new(pipeline(d, &draw_layout, &module(whole), vs, fs, (LIGHT, 1), blend, strip))));
            let Made::Render(p) = made else { unreachable!() };
            p
        };
        let over = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let spark = render(v.has("look"), "spark", "vs_spark", "fs_spark", over, true);
        let puff = render(false, "puff", "vs_puff", "fs_puff", over, true);
        let breath = (v.kind == Kind::Thanks).then(|| render(true, "breath", "vs_breath", "fs_breath", over, true));
        let tile = (v.kind == Kind::Closing).then(|| render(true, "tile", "vs_tile", "fs_tile", over, true));
        if let Some(e) = pollster_lite(scope.pop()) {
            self.made.lock().unwrap_or_else(|e| e.into_inner()).clear();
            return Err(said(&e, &own, v));
        }
        let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
        let compose_layout = layout(&self.compose);
        let mut whole = String::new();
        let compose = self
            .onto
            .iter()
            .map(|onto| {
                whole = text(&COMPOSE, Some(&common_of(v)), !onto.0.is_srgb());
                let lay = |fs: &str, blend| {
                    let made = self.cached(&whole, &format!("{fs} {onto:?}"), || Made::Render(Arc::new(pipeline(d, &compose_layout, &module(&whole), "vs_compose", fs, *onto, blend, false))));
                    let Made::Render(p) = made else { unreachable!() };
                    p
                };
                (lay("fs_compose", over), (v.kind == Kind::Background).then(|| lay("fs_light", Some(LIT))))
            })
            .collect();
        if let Some(e) = pollster_lite(scope.pop()) {
            self.made.lock().unwrap_or_else(|e| e.into_inner()).clear();
            return Err(said(&e, &whole, v));
        }
        let buffer = |label, size: u64, usage| d.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        use wgpu::BufferUsages as For;
        let sparks = u64::from(MAX_ORBS * (2 + v.trail + v.dust) + v.sparks + v.extra);
        Ok(Show {
            variant: v.clone(),
            work,
            own_work,
            spark,
            puff,
            breath,
            tile,
            compose,
            scene: buffer("fireworks scene", size_of::<Scene>() as u64, For::UNIFORM),
            tiles: buffer("fireworks tiles", (MAX_TILES * size_of::<Tile>()) as u64, For::STORAGE),
            eyes: buffer("fireworks eyes", STEP * (EYES * PARTS) as u64, For::UNIFORM),
            passes: buffer("fireworks passes", STEP * (EYES * SPILLS) as u64, For::UNIFORM),
            sparks: buffer("fireworks sparks", sparks * SPARK, For::STORAGE | For::COPY_SRC),
            puffs: buffer("fireworks puffs", u64::from(MAX_ORBS + v.puffs) * PUFF, For::STORAGE),
            lamps: buffer("fireworks lamps", u64::from(MAX_ORBS) * LAMP, For::STORAGE),
            args: buffer("fireworks counts", 32, For::STORAGE | For::INDIRECT | For::COPY_SRC),
        })
    }

    /// Draws a moment of it into `to`, a target of `size` pixels of the engine's first kind, whose eyes' parts it replaces.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, enc: &mut wgpu::CommandEncoder, show: &Show, targets: &mut Targets, m: &Moment, tiles: &[Tile], orbs: u32, picture: Option<&wgpu::TextureView>, eyes: &[Eye], to: &wgpu::TextureView, size: [u32; 2]) {
        let Some(ready) = self.prepare(enc, show, targets, m, tiles, orbs, picture, eyes, size) else { return };
        self.put(enc, show, &ready, eyes, to);
    }

    /// Draws a moment of a thanks message into `to`, as [`Engine::draw`] does of the others ([`Engine::say`]).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_message(&self, enc: &mut wgpu::CommandEncoder, show: &Show, targets: &mut Targets, m: &Moment, message: &Written, eyes: &[Eye], to: &wgpu::TextureView, size: [u32; 2]) {
        let Some(ready) = self.say(enc, show, targets, m, message, eyes, size) else { return };
        self.put(enc, show, &ready, eyes, to);
    }

    fn put(&self, enc: &mut wgpu::CommandEncoder, show: &Show, ready: &Ready, eyes: &[Eye], to: &wgpu::TextureView) {
        let mut pass = begin(enc, to, wgpu::Color::TRANSPARENT);
        for (n, e) in eyes.iter().take(EYES).enumerate() {
            window(&mut pass, e.rect, 1);
            self.lay(&mut pass, show, ready, 0, n);
        }
    }

    /// Lays what was worked out for eye `n` over what `pass` has there, in the viewport that is set: its target is the engine's `onto`th kind.
    /// Fireworks of a background light what they are laid over first.
    pub fn lay(&self, pass: &mut wgpu::RenderPass, show: &Show, ready: &Ready, onto: usize, n: usize) {
        let Some((over, light)) = show.compose.get(onto) else { return };
        pass.set_bind_group(0, &ready.scene, &[]);
        pass.set_bind_group(1, &ready.compose, &[((n * PARTS) as u64 * STEP) as u32]);
        for p in light.iter().chain([over]) {
            pass.set_pipeline(p);
            pass.draw(0..3, 0..1);
        }
    }

    /// Puts a message into the card's memory (13 MB).
    pub fn write(&self, words: &Words) -> Written {
        let data = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("fireworks message"), size: size_of_val(&words.data[..]) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        self.queue.write_buffer(&data, 0, bytemuck::cast_slice(&words.data));
        let size = wgpu::Extent3d { width: words.size[0], height: words.size[1], depth_or_array_layers: 1 };
        let t = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fireworks letters"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(t.as_image_copy(), &words.picture, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.width * 4), rows_per_image: Some(size.height) }, size);
        Written { data, letters: t.create_view(&Default::default()) }
    }

    /// Works out a moment of a thanks message, as [`Engine::prepare`] does of the others: `m.eye` and `m.ahead` are where the head was as it began, and stay
    /// so; `eyes` where they are now.
    pub fn say(&self, enc: &mut wgpu::CommandEncoder, show: &Show, targets: &mut Targets, m: &Moment, message: &Written, eyes: &[Eye], size: [u32; 2]) -> Option<Ready> {
        self.prepare_all(enc, show, targets, m, &[], 0, None, Some(message), eyes, size)
    }

    /// Works out a moment of it for a target of `size` pixels, with the eyes' parts in it, all but its last step ([`Engine::lay`]). `tiles`: a closing's; the first `orbs` of them
    /// become orbs, the rest are sheets under them. `picture`: what the tiles show, in the screen's own values as they are read (linear if its format is sRGB).
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(&self, enc: &mut wgpu::CommandEncoder, show: &Show, targets: &mut Targets, m: &Moment, tiles: &[Tile], orbs: u32, picture: Option<&wgpu::TextureView>, eyes: &[Eye], size: [u32; 2]) -> Option<Ready> {
        self.prepare_all(enc, show, targets, m, tiles, orbs, picture, None, eyes, size)
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_all(&self, enc: &mut wgpu::CommandEncoder, show: &Show, targets: &mut Targets, m: &Moment, tiles: &[Tile], orbs: u32, picture: Option<&wgpu::TextureView>, message: Option<&Written>, eyes: &[Eye], size: [u32; 2]) -> Option<Ready> {
        let (d, q, v) = (&self.device, &self.queue, &show.variant);
        let closing = v.kind == Kind::Closing;
        let tiles = &tiles[..tiles.len().min(MAX_TILES)];
        let orbs = if closing { orbs.min(MAX_ORBS).min(tiles.len() as u32) } else { v.orbs };
        if closing && orbs == 0 || (v.kind == Kind::Thanks) != message.is_some() {
            return None;
        }
        // The world is written larger round the user than it is; seen from between larger eyes, that is the same picture.
        let by = if v.kind == Kind::Background { 1.0 } else { PER_METRE };
        let count = orbs * (2 + v.trail + v.dust) + v.sparks + v.extra;
        let puffs = orbs + v.puffs;
        let ahead = m.ahead;
        q.write_buffer(
            &show.scene,
            0,
            bytemuck::bytes_of(&Scene {
                t: m.t * v.pace,
                secs: v.secs * v.pace,
                orbs: orbs as f32,
                tiles: tiles.len() as f32,
                eye: m.eye,
                edge: eyes.first().map_or(0.0, |e| e.left),
                ahead,
                seed: m.seed,
                right: [-ahead[2], 0.0, ahead[0]],
                calm: m.calm,
                day: m.day,
                share: m.share,
                count,
                puffs,
                tones: m.tones.map(|[r, g, b]| [r, g, b, 1.0]),
                wash: [m.wash, m.coarse, m.high, 0.0],
            }),
        );
        if !tiles.is_empty() {
            let tiles: Vec<Tile> = tiles.iter().map(|t| t.larger(m.eye, by)).collect();
            q.write_buffer(&show.tiles, 0, bytemuck::cast_slice(&tiles));
        }
        let quarter = [size[0].div_ceil(4), size[1].div_ceil(4)];
        let over = [1.0 / size[0] as f32, 1.0 / size[1] as f32, 0.25 / quarter[0] as f32, 0.25 / quarter[1] as f32];
        let eyes = &eyes[..eyes.len().min(EYES)];
        // For each eye: the sharp picture and the soft one.
        let mut data = vec![0u8; STEP as usize * PARTS * eyes.len()];
        for (n, e) in eyes.iter().enumerate() {
            for part in 0..PARTS {
                let fine = if part == 0 { 1.0 } else { 0.25 };
                let one = EyeData {
                    at: larger(e.at, m.eye, by),
                    per: e.per * fine,
                    right: e.right,
                    left: e.left,
                    up: e.up,
                    low: e.low,
                    ahead: e.ahead,
                    pad: 0.0,
                    rect: e.rect.map(|v| v as f32 * fine),
                    over,
                };
                let at = (n * PARTS + part) * STEP as usize;
                data[at..at + size_of::<EyeData>()].copy_from_slice(bytemuck::bytes_of(&one));
            }
        }
        q.write_buffer(&show.eyes, 0, &data);

        let kept = targets.of(d, size);
        let group = |layout: &wgpu::BindGroupLayout, entries: &[wgpu::BindingResource]| {
            let entries: Vec<_> = entries.iter().enumerate().map(|(n, r)| wgpu::BindGroupEntry { binding: n as u32, resource: r.clone() }).collect();
            d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })
        };
        let one_of = |buffer, size: usize| wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer, offset: 0, size: NonZeroU64::new(size as u64) });
        let view = wgpu::BindingResource::TextureView;
        let smooth = wgpu::BindingResource::Sampler(&self.smooth);
        let scene = match message {
            None => group(&self.scene, &[show.scene.as_entire_binding(), show.tiles.as_entire_binding(), self.points.as_entire_binding()]),
            Some(w) => group(&self.said, &[show.scene.as_entire_binding(), show.tiles.as_entire_binding(), self.points.as_entire_binding(), w.data.as_entire_binding(), view(&w.letters), smooth.clone()]),
        };
        let work = group(&self.work, &[show.sparks.as_entire_binding(), show.puffs.as_entire_binding(), show.lamps.as_entire_binding(), show.args.as_entire_binding(), view(picture.unwrap_or(&self.plain))]);
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("fireworks work"), timestamp_writes: None });
            pass.set_bind_group(0, &scene, &[]);
            pass.set_bind_group(1, &work, &[]);
            pass.set_pipeline(&show.work[0]);
            pass.dispatch_workgroups(1, 1, 1);
            let shells = if show.own_work.is_some() { count - show.variant.sparks - show.variant.extra } else { count };
            pass.set_pipeline(&show.work[1]);
            pass.dispatch_workgroups(shells.min(4096).div_ceil(64), shells.div_ceil(4096), 1);
            if let Some(own) = &show.own_work {
                for (program, many) in own.iter().zip([show.variant.sparks, show.variant.extra]) {
                    pass.set_pipeline(program);
                    pass.dispatch_workgroups(many.min(4096).div_ceil(64), many.div_ceil(4096), 1);
                }
            }
            pass.set_pipeline(&show.work[2]);
            pass.dispatch_workgroups(puffs.div_ceil(16), 1, 1);
        }
        let draw = group(&self.draw, &[one_of(&show.eyes, size_of::<EyeData>()), show.sparks.as_entire_binding(), show.puffs.as_entire_binding(), show.lamps.as_entire_binding(), view(picture.unwrap_or(&self.plain)), smooth.clone()]);
        let at = |n: usize, part: usize| ((n * PARTS + part) as u64 * STEP) as u32;
        {
            let mut pass = begin(enc, &kept.soft, wgpu::Color::TRANSPARENT);
            pass.set_bind_group(0, &scene, &[]);
            for (n, e) in eyes.iter().enumerate() {
                window(&mut pass, e.rect, 4);
                pass.set_bind_group(1, &draw, &[at(n, 1)]);
                if let Some(breath) = &show.breath {
                    pass.set_pipeline(breath);
                    pass.draw(0..4, 0..1);
                }
                pass.set_pipeline(&show.puff);
                pass.draw(0..4, 0..puffs);
            }
        }
        {
            let mut pass = begin(enc, &kept.sharp, wgpu::Color::TRANSPARENT);
            pass.set_bind_group(0, &scene, &[]);
            for (n, e) in eyes.iter().enumerate() {
                window(&mut pass, e.rect, 1);
                pass.set_bind_group(1, &draw, &[at(n, 0)]);
                if let Some(tile) = &show.tile {
                    pass.set_pipeline(tile);
                    pass.draw(0..4, 0..tiles.len() as u32);
                }
                pass.set_pipeline(&show.spark);
                pass.draw_indirect(&show.args, 0);
            }
        }
        self.spill(enc, show, kept, eyes, size, &group, &smooth);
        let compose = group(&self.compose, &[one_of(&show.eyes, size_of::<EyeData>()), view(&kept.sharp), view(&kept.soft), view(&kept.spilt[0]), smooth, view(&kept.spilt[2])]);
        Some(Ready { scene, compose })
    }

    /// The light round what is bright: the sharp picture smaller and smaller, and up again, each step added to the finer one.
    #[allow(clippy::too_many_arguments)]
    fn spill(&self, enc: &mut wgpu::CommandEncoder, show: &Show, kept: &crate::Kept, eyes: &[Eye], size: [u32; 2], group: &dyn Fn(&wgpu::BindGroupLayout, &[wgpu::BindingResource]) -> wgpu::BindGroup, smooth: &wgpu::BindingResource) {
        // From which picture (0 the sharp one, 1 to 4 the smaller ones) to which, with which program.
        const STEPS: [(usize, usize, usize, f32); SPILLS] = [(0, 1, 0, 1.0), (1, 2, 1, 1.0), (2, 3, 1, 1.0), (3, 4, 1, 1.0), (4, 3, 2, 0.95), (3, 2, 2, 0.9), (2, 1, 2, 0.85)];
        const BY: [u32; 5] = [1, 4, 8, 16, 32];
        let pictures = [&kept.sharp, &kept.spilt[0], &kept.spilt[1], &kept.spilt[2], &kept.spilt[3]];
        let mut data = vec![0u8; STEP as usize * SPILLS * eyes.len()];
        for (n, e) in eyes.iter().enumerate() {
            for (s, (a, _, _, gain)) in STEPS.iter().enumerate() {
                let by = BY[*a];
                let r = e.rect.map(|v| v as f32 / by as f32);
                let one = PassData { to: [0.0; 4], from: r, over: [1.0 / size[0].div_ceil(by) as f32, 1.0 / size[1].div_ceil(by) as f32, 0.0, 0.0], how: [*gain, 0.0, 0.0, 0.0] };
                let at = (n * SPILLS + s) * STEP as usize;
                data[at..at + size_of::<PassData>()].copy_from_slice(bytemuck::bytes_of(&one));
            }
        }
        self.queue.write_buffer(&show.passes, 0, &data);
        for (s, (a, b, program, _)) in STEPS.iter().enumerate() {
            let one = wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &show.passes, offset: 0, size: NonZeroU64::new(size_of::<PassData>() as u64) });
            let bind = group(&self.finish, &[one, wgpu::BindingResource::TextureView(pictures[*a]), wgpu::BindingResource::TextureView(&self.plain), smooth.clone()]);
            let load = if *program == 2 { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) };
            let mut pass = begin_with(enc, pictures[*b], load);
            pass.set_pipeline(&self.down[*program]);
            for (n, e) in eyes.iter().enumerate() {
                window(&mut pass, e.rect, BY[*b]);
                pass.set_bind_group(0, &bind, &[((n * SPILLS + s) as u64 * STEP) as u32]);
                pass.draw(0..3, 0..1);
            }
        }
    }
}

fn begin<'a>(enc: &'a mut wgpu::CommandEncoder, to: &wgpu::TextureView, clear: wgpu::Color) -> wgpu::RenderPass<'a> {
    begin_with(enc, to, wgpu::LoadOp::Clear(clear))
}
fn begin_with<'a>(enc: &'a mut wgpu::CommandEncoder, to: &wgpu::TextureView, load: wgpu::LoadOp<wgpu::Color>) -> wgpu::RenderPass<'a> {
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("fireworks"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: to, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } })],
        ..Default::default()
    })
}

/// An eye's part of a target `by` times coarser.
fn window(pass: &mut wgpu::RenderPass, rect: [u32; 4], by: u32) {
    let [x, y, w, h] = [rect[0] / by, rect[1] / by, rect[2].div_ceil(by).max(1), rect[3].div_ceil(by).max(1)];
    pass.set_viewport(x as f32, y as f32, rect[2] as f32 / by as f32, rect[3] as f32 / by as f32, 0.0, 1.0);
    pass.set_scissor_rect(x, y, w, h);
}

#[allow(clippy::too_many_arguments)]
fn pipeline(d: &wgpu::Device, layout: &wgpu::PipelineLayout, m: &wgpu::ShaderModule, vs: &str, fs: &str, (format, samples): Onto, blend: Option<wgpu::BlendState>, strip: bool) -> wgpu::RenderPipeline {
    let topology = if strip { wgpu::PrimitiveTopology::TriangleStrip } else { wgpu::PrimitiveTopology::TriangleList };
    d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fs),
        layout: Some(layout),
        vertex: wgpu::VertexState { module: m, entry_point: Some(vs), compilation_options: Default::default(), buffers: &[] },
        primitive: wgpu::PrimitiveState { topology, ..Default::default() },
        depth_stencil: None,
        multisample: wgpu::MultisampleState { count: samples.max(1), ..Default::default() },
        fragment: Some(wgpu::FragmentState { module: m, entry_point: Some(fs), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })] }),
        multiview_mask: None,
        cache: None,
    })
}

/// An error scope's answer is there at once on the desktop: no runtime is needed to wait for it.
fn pollster_lite<T>(f: impl Future<Output = T>) -> T {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every kind's programs are right with nothing of a variant's own, so that a message's parts never break a closing or a background.
    #[test]
    fn every_kind_reads() {
        for kind in [Kind::Closing, Kind::Background, Kind::Thanks] {
            let head = "//! name: Empty\n//! secs: 2\n//! puffs: 4\n";
            let head = if kind == Kind::Thanks { head.replace("secs: 2", "secs: 17\n//! word: 4 6\n//! lines: 8 16\n//! extra: 2000") } else { head.into() };
            let v = Variant::read("empty", "test", kind, &head).unwrap();
            reads(&v);
        }
    }
    fn reads(v: &Variant) {
        for (name, stage) in [("work", WORK), ("draw", DRAW), ("compose", COMPOSE)] {
            for encode in [false, true] {
                // (The last step is one for all of a kind.)
                let v = if name == "compose" { &common_of(v) } else { v };
                let all = text(stage, Some(v), encode);
                let module = wgpu::naga::front::wgsl::parse_str(&all).unwrap_or_else(|e| panic!("{} {name}: {}", v.id, e.emit_to_string(&all)));
                wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("{} {name}: {e:?}", v.id));
            }
        }
    }

    /// So are those of all that the app shows.
    #[test]
    fn everything_shown_reads() {
        use crate::shown::{backgrounds, closings, thanks};
        closings().iter().chain(backgrounds()).chain([false, true].iter().filter_map(|calm| thanks(*calm))).for_each(reads);
    }
}
