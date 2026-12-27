//! The backgrounds a person can lay behind the window's pages (Settings, Appearance): the ones orbiters.cc offers for
//! profiles (`frontend/src/components/personalization`), the same scenes with the same parameters, motion and timing, in
//! WGSL ([`scenes`]), laid behind the page as the website lays them (`composite.wgsl`).
//!
//! A scene is drawn into a texture of its own, and only when its time moves on: the interface can draw as often as it
//! likes over the same picture, and a scene that stands still costs one textured triangle a frame. Its time is the
//! caller's ([`Time`]), and so is asking for frames.

mod glow_cache;
mod made;
mod scenes;
mod stage;

pub use glow_cache::paint_glow;
pub use stage::{system_reduces_motion, Motion, Stage, CROSSFADE, SHOWN_BY};

use crate::look;
use egui::{Color32, Id, Painter, Rect, Vec2};
use egui_wgpu::wgpu;
use scenes::{Onto, Pipelines, Scenic};
use std::collections::HashMap;

/// The website's backgrounds, in its order (`backgroundCatalog.js`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Scene {
    /// Orbiters' own glow, as before there were others.
    #[default]
    None,
    /// Aero Shards 1: the first one, as the website drew it before react-bits' current one (`aero-shards`).
    AeroShards,
    /// Aero Shards 2: react-bits' current one, with the look Enzo chose (`aero-shards-2`).
    AeroShards2,
    NeonGlyphs,
    Grainient,
    GradientWaves,
    PatternWaves,
    GradientAscii,
    WindowLight,
    /// Knitted wool through a macro lens, drifting slowly (batch 1232): `wool-stitches`.
    WoolStitches,
}

impl Scene {
    pub const ALL: [Scene; 10] = [
        Scene::None,
        Scene::AeroShards,
        Scene::AeroShards2,
        Scene::NeonGlyphs,
        Scene::Grainient,
        Scene::GradientWaves,
        Scene::PatternWaves,
        Scene::GradientAscii,
        Scene::WindowLight,
        Scene::WoolStitches,
    ];

    /// The website's id.
    pub fn id(self) -> &'static str {
        match self {
            Scene::None => "none",
            Scene::AeroShards => "aero-shards",
            Scene::AeroShards2 => "aero-shards-2",
            Scene::NeonGlyphs => "neon-glyphs",
            Scene::Grainient => "grainient",
            Scene::GradientWaves => "gradient-waves",
            Scene::PatternWaves => "pattern-waves",
            Scene::GradientAscii => "gradient-ascii",
            Scene::WindowLight => "leaf-shadow",
            Scene::WoolStitches => "wool-stitches",
        }
    }

    pub fn of_id(id: &str) -> Option<Scene> {
        Scene::ALL.into_iter().find(|s| s.id() == id)
    }

    /// How present it is behind a page (`personalization.css`).
    fn opacity(self) -> f32 {
        match self {
            Scene::WindowLight => 0.58,
            Scene::GradientAscii => 0.5,
            // Few small lights at a time vanish under less (the website's, `personalization.css`).
            Scene::NeonGlyphs => 0.72,
            _ => 0.38,
        }
    }

    /// Its colours unless others are chosen: the website's defaults (Window Light has its own).
    pub fn colors(self) -> [Color32; 3] {
        match self {
            Scene::WindowLight => [Color32::from_rgb(0x07, 0x06, 0x0b), Color32::from_rgb(0x8f, 0x7f, 0xf0), Color32::from_rgb(0x24, 0x1a, 0x45)],
            // The website's (`backgroundCatalog.js`): its ground, react-bits' cyan and pink.
            Scene::NeonGlyphs => [Color32::from_rgb(0x07, 0x06, 0x0d), Color32::from_rgb(0x6f, 0xd6, 0xf7), Color32::from_rgb(0xea, 0x6f, 0xe0)],
            // The reference's first look: charcoal yarn, snowflakes in off-white (the middle is between them).
            Scene::WoolStitches => [Color32::from_rgb(0x36, 0x31, 0x3d), Color32::from_rgb(0x95, 0x91, 0x94), Color32::from_rgb(0xf4, 0xf1, 0xec)],
            _ => [Color32::from_rgb(0x12, 0x0f, 0x17), Color32::from_rgb(0x89, 0x6a, 0xbd), Color32::from_rgb(0xa8, 0x55, 0xf7)],
        }
    }
}

/// The website's signature colour unless another is chosen (Gradient ASCII's accent).
pub const PRIMARY: Color32 = Color32::from_rgb(0x33, 0x8e, 0xf7);

/// A background as chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Backdrop {
    pub scene: Scene,
    pub colors: [Color32; 3],
    pub primary: Color32,
}

impl Backdrop {
    /// `scene` in the website's own colours.
    pub fn of(scene: Scene) -> Self {
        Self { scene, colors: scene.colors(), primary: PRIMARY }
    }

    /// `scene` in colours stepped from `primary` as the website's own step (near black, a muted middle, the colour itself):
    /// what the app draws a background in when its colours follow the accent, Orbiters - N4N0's own look among them.
    pub fn in_accent(scene: Scene, primary: Color32) -> Self {
        let k = look::Oklch::of(primary);
        let of = |l: f32, most: f32| look::Oklch { l, c: k.c.min(most), h: k.h }.color();
        let colors = match scene {
            Scene::WindowLight => [of(0.13, 0.02), of(0.68, 0.15), of(0.25, 0.08)],
            // A yarn as dark as the reference's charcoal, the motif in the colour itself, light enough to be wool.
            Scene::WoolStitches => [of(0.3, 0.035), of(0.55, 0.1), of(0.8, 0.16)],
            _ => [of(0.18, 0.025), of(0.58, 0.12), of(0.64, 0.2)],
        };
        Self { scene, colors, primary }
    }

    /// The brightest it can be over the width of a word: what [`Backdrop::veil`] reckons with.
    fn peak(&self) -> Color32 {
        let [a, b, c] = self.colors;
        let brightest = |list: &[Color32]| list.iter().copied().max_by(|x, y| look::luminance(*x).total_cmp(&look::luminance(*y))).unwrap_or(a);
        let lit = |x: Color32, t: f32| crate::theme::mix(x, Color32::WHITE, t);
        match self.scene {
            Scene::None => Color32::BLACK,
            // Its core: the light colour most of the way to white, under the glyphs' own light.
            Scene::GradientAscii => brightest(&[lit(c, 0.85), a, b]),
            // Lit facets and their bloom.
            Scene::AeroShards | Scene::AeroShards2 => brightest(&[lit(c, 0.4), a, b]),
            // Small glyphs, few at a time: a word lies over one or two of them and the dark between, so what it lies on is
            // the glyphs' colours halfway to the ground.
            Scene::NeonGlyphs => brightest(&[crate::theme::mix(b, a, 0.45), crate::theme::mix(c, a, 0.45)]),
            // Its contrast pushes the brighter colours up.
            Scene::Grainient => brightest(&[lit(a, 0.15), lit(b, 0.15), lit(c, 0.15)]),
            Scene::WindowLight => lit(b, 0.2),
            Scene::GradientWaves => brightest(&[a, b, c]),
            // Its dots' cores come out a shade over their colour where they overlap at a crest: measured in the app's Home at Orbiters N4N0's look (green, batch
            // 1208), (7, 55, 31) behind the small grey captions near the window's top, which read 4.48:1 lightened for the colour alone (4.66:1 now).
            Scene::PatternWaves => lit(brightest(&[a, b, c]), 0.1),
            // The motif's yarn where the light and its sheen catch it, with its bloom.
            Scene::WoolStitches => brightest(&[lit(c, 0.1), a]),
        }
    }

    /// What the words of the pages in `tokens` need over it: how dark a veil, and the brightest they then lie on. The scene is
    /// left as bright as can be: the quieter words get lighter first ([`look::Tokens::over`], up to the second text step), and only
    /// what that step cannot be read on is darkened, with as little black as brings it to AA, after the website's own
    /// wash. The same rule for every scene, whatever its colours.
    pub fn under(&self, tokens: &look::Tokens) -> (f32, Color32) {
        if self.scene == Scene::None {
            return (0.0, tokens.ink_950);
        }
        under_peak(self.peak(), self.scene.opacity(), tokens)
    }
}

/// How present a picture of the person's own is behind a page, before the wash and the veil every background has.
pub const PICTURE_OPACITY: f32 = 0.7;

/// [`Backdrop::under`] for anything laid at `opacity` whose brightest, over the width of a word, is `peak` (a picture of the
/// person's own): the same rule.
pub fn under_peak(peak: Color32, opacity: f32, tokens: &look::Tokens) -> (f32, Color32) {
    let page = tokens.ink_950;
    // The wash is a quarter at the top of the window: least where the page's headings are.
    let washed = crate::theme::mix(peak, page, 0.25);
    let seen = crate::theme::mix(page, washed, opacity);
    let veil = look::veil_for(tokens.fg_2, seen, look::AA);
    (veil, look::over(crate::theme::black(veil), seen))
}

/// [`under_peak`] for the person's own picture or video under their filter (batch 1232): the picture whole under the
/// website's wash, then `filter` at `opacity` over it. The filter the page's own dark at 30 % is the look of before (the
/// picture at [`PICTURE_OPACITY`] over the page). Whatever the filter, the veil brings the words to AA over what it leaves.
pub fn under_filtered(peak: Color32, filter: Color32, opacity: f32, tokens: &look::Tokens) -> (f32, Color32) {
    let page = tokens.ink_950;
    let washed = crate::theme::mix(peak, page, 0.25);
    let seen = crate::theme::mix(washed, filter, opacity.clamp(0.0, 1.0));
    let veil = look::veil_for(tokens.fg_2, seen, look::AA);
    (veil, look::over(crate::theme::black(veil), seen))
}

/// Where a scene's motion is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Time {
    /// Seconds it moved for since it was shown.
    pub moved: f64,
    /// Its still frame: what it shows with reduced motion (the website's, where it has one).
    pub still: bool,
    /// Where the pointer is over the window, from its middle (-0.5 to 0.5 across and down), while it is there and the window
    /// in front; nothing otherwise. Aero Shards 2 leans its camera toward it (react-bits' parallax).
    pub lean: [f32; 2],
}

impl Time {
    pub const STILL: Time = Time { moved: 0.0, still: true, lean: [0.0; 2] };

    /// Moved for `moved` seconds, with no pointer to lean toward.
    pub const fn moved(moved: f64) -> Time {
        Time { moved, still: false, lean: [0.0; 2] }
    }
}

/// How it is laid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Laid {
    /// 0 to 1, over the background's own opacity.
    pub fade: f32,
    /// [`Backdrop::veil`], or none.
    pub veil: f32,
    /// A picture of it alone: at full opacity, without the wash (the picker's tiles).
    pub picture: bool,
    /// The scene's size in points when it is not where it is painted (a picture of a page-sized one, made smaller).
    pub size: Option<Vec2>,
    /// Corner radius.
    pub radius: f32,
}

impl Laid {
    pub const PAGE: Laid = Laid { fade: 1.0, veil: 0.0, picture: false, size: None, radius: 0.0 };
}

impl Scene {
    /// How often it is drawn a second while it moves, at most: the slow ones look the same at a third fewer frames.
    pub fn fps(self) -> f64 {
        match self {
            Scene::AeroShards => 24.0,
            // Its ribbons flow slowly: fifteen pictures a second keep them smooth (react-bits draws sixty, each a glass prism per pixel).
            Scene::AeroShards2 => 15.0,
            // Its glyphs drift slowly and change a few times a second; each picture is the costliest.
            Scene::NeonGlyphs => 12.0,
            // The fabric drifts four points a second: a third of a point a picture at twelve.
            Scene::WoolStitches => 12.0,
            _ => 15.0,
        }
    }
}

/// Paints `backdrop` over `rect`. `id` names its textures: keep it stable. Nothing is drawn for [`Scene::None`].
pub fn paint(painter: &Painter, id: Id, rect: Rect, backdrop: &Backdrop, time: Time, laid: Laid) {
    if backdrop.scene == Scene::None || rect.width() < 1.0 || rect.height() < 1.0 || laid.fade <= 0.002 {
        return;
    }
    let ctx = painter.ctx();
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(Id::unique(PAINTED), pass));
    let frame = if time.still { -1 } else { (time.moved * backdrop.scene.fps()).floor() as i64 };
    let of = |c: Color32| [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, 1.0];
    let [a, b, c] = backdrop.colors;
    let over = Over {
        frame: [rect.width(), rect.height(), if laid.picture { laid.fade } else { backdrop.scene.opacity() * laid.fade }, laid.veil.clamp(0.0, 1.0) * laid.fade],
        extra: [0.0, ctx.pixels_per_point(), 1.0, if laid.picture { 1.0 } else { 0.0 }],
        a: of(a),
        b: of(b),
        c: of(c),
        page: { let [r, g, b, _] = of(crate::theme::ink_950()); [r, g, b, laid.radius] },
    };
    let size = laid.size.unwrap_or(rect.size());
    let opaque = !laid.picture && laid.radius <= 0.5 && laid.fade >= 0.999;
    let callback = BackgroundCallback { id, backdrop: *backdrop, time, frame, css: [size.x, size.y], ppp: ctx.pixels_per_point(), picture_tile: laid.picture, opaque, over, pass, rect, ctx: ctx.clone() };
    painter.add(egui_wgpu::Callback::new_paint_callback(rect, callback));
}

/// Gives back what backgrounds no longer painted hold, when none is: nothing else would look after the last of them. To call
/// each frame nothing else here is painted; it costs one look at egui's memory.
pub fn tidy(painter: &Painter, rect: Rect) {
    let ctx = painter.ctx();
    let pass = ctx.cumulative_pass_nr();
    let due = ctx.data_mut(|d| {
        let due = d.get_temp::<u64>(Id::unique(PAINTED)).is_some_and(|last| pass >= last + FORGET_AFTER);
        if due {
            d.remove_temp::<u64>(Id::unique(PAINTED));
        }
        due
    });
    if due {
        painter.add(egui_wgpu::Callback::new_paint_callback(rect, Tidy { pass }));
    }
}

/// The scenes the GPU refused (their pipelines or a picture of them) and not said yet, by the website's ids: the window says
/// each in its log ([`take_refused`]). A refused scene is never drawn again by that renderer, so that no frame of the window is
/// ever thrown away for it (black).
static NEWS: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());

/// The scenes refused since the last call.
pub fn take_refused() -> Vec<&'static str> {
    NEWS.lock().map(|mut n| std::mem::take(&mut *n)).unwrap_or_default()
}

/// The scenes a renderer refused: their pipelines, or a picture of them.
pub fn refused(resources: &egui_wgpu::CallbackResources) -> Vec<Scene> {
    let Some(res) = resources.get::<BackgroundResources>() else { return Vec::new() };
    Scene::ALL.into_iter().filter(|s| res.refused.contains(s) || res.pipelines.refused(*s)).collect()
}

/// `scene` refused by the GPU for `error`: left out from now on; what the GPU said goes to the standard error, the scene's
/// id to the window's log ([`take_refused`]).
fn note_refusal(scene: Scene, error: &wgpu::Error) {
    use std::io::Write as _;
    if let Ok(mut n) = NEWS.lock() {
        if !n.contains(&scene.id()) {
            n.push(scene.id());
        }
    }
    let _ = writeln!(std::io::stderr(), "background {}: left out, the GPU refused it: {error}", scene.id()); // i18n: not shown (a developer's console)
}

/// Where a context notes the last pass a background was painted in.
const PAINTED: &str = "orbiters-background-painted";

struct Tidy {
    pass: u64,
}

impl egui_wgpu::CallbackTrait for Tidy {
    fn prepare(&self, _: &wgpu::Device, _: &wgpu::Queue, _: &egui_wgpu::ScreenDescriptor, _: &mut wgpu::CommandEncoder, resources: &mut egui_wgpu::CallbackResources) -> Vec<wgpu::CommandBuffer> {
        if let Some(res) = resources.get_mut::<BackgroundResources>() {
            res.shown.retain(|_, s| s.pass + FORGET_AFTER > self.pass);
        }
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, _pass: &mut wgpu::RenderPass<'static>, _resources: &egui_wgpu::CallbackResources) {}
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Over {
    frame: [f32; 4],
    extra: [f32; 4],
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    page: [f32; 4],
}

/// GPU objects of the backgrounds, kept in egui-wgpu's callback resources: pipelines made the first time a scene shows,
/// textures while it does.
pub struct BackgroundResources {
    pipelines: Pipelines,
    onto: Onto,
    /// Scenes a picture of which the GPU refused: never drawn again here.
    refused: std::collections::HashSet<Scene>,
    /// Scenes whose draw pass already passed GPU error-scope validation once: subsequent animation frames record
    /// directly into egui's command encoder without per-frame error-scope roundtrips or extra command buffer submits.
    verified: std::collections::HashSet<Scene>,
    sampler: wgpu::Sampler,
    linear_target: bool,
    shown: HashMap<Id, Shown>,
    /// Cached quarter-res glow background (`paint_glow`).
    glow: Option<glow_cache::GlowCache>,
    /// Scenes drawn since the start (tests, the bench).
    drawn: u64,
    /// What was painted in the pass `painted_in`, in order (`None`: the glow), and where: what [`again`] draws.
    painted: Vec<(Option<Id>, Rect)>,
    painted_in: u64,
}

impl BackgroundResources {
    fn painted(&mut self, what: Option<Id>, rect: Rect, pass: u64) {
        if self.painted_in != pass {
            self.painted.clear();
            self.painted_in = pass;
        }
        self.painted.push((what, rect));
    }
}

struct Shown {
    scene: Scenic,
    /// The backdrop and the frame of its time in the texture.
    drawn: Option<(Backdrop, i64)>,
    uniforms: wgpu::Buffer,
    last_over: Option<Over>,
    bind: wgpu::BindGroup,
    pass: u64,
    again: Option<(wgpu::Buffer, wgpu::BindGroup)>,
}

/// The pipelines of [`again`].
pub(crate) struct AgainPipelines {
    scene: wgpu::RenderPipeline,
    glow: wgpu::RenderPipeline,
}

impl AgainPipelines {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let over = |blend| Some(wgpu::ColorTargetState { format: crate::blur::OFFSCREEN, blend, write_mask: wgpu::ColorWrites::ALL });
        Self {
            scene: scenes::pipeline(device, concat!(include_str!("full.wgsl"), include_str!("composite.wgsl")), "vs_full", &[over(Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING))], 1),
            glow: scenes::pipeline(device, glow_cache::BLIT_SHADER, "vs_main", &[over(None)], 1),
        }
    }
}

/// A background's picture drawn once more, into a copy of the window ([`crate::backdrop`]): the picture is there already, so
/// this is one textured triangle.
pub(crate) struct Again {
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
}

impl Again {
    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'static>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Whether a background fills `area` (the little pictures of the picker do not).
fn fills(rect: &Rect, area: &Rect) -> bool {
    (rect.min - area.min).abs().max_elem() < 1.0 && (rect.max - area.max).abs().max_elem() < 1.0
}

/// Tells the pictures of the backgrounds that fill `area` in this pass apart from those of another moment. 0: none does.
pub(crate) fn stamp(resources: &egui_wgpu::CallbackResources, area: Rect, pass: u64) -> u64 {
    use std::hash::{Hash, Hasher};
    let Some(res) = resources.get::<BackgroundResources>().filter(|r| r.painted_in == pass) else { return 0 };
    let mut h = crate::blur::Fingerprint::default();
    let mut any = false;
    for (what, _) in res.painted.iter().filter(|(_, r)| fills(r, &area)) {
        any = true;
        match what {
            Some(id) => {
                let Some(shown) = res.shown.get(id) else { continue };
                (id, shown.drawn).hash(&mut h);
                h.write(bytemuck::bytes_of(&shown.last_over.unwrap_or(bytemuck::Zeroable::zeroed())));
            }
            None => {
                if let Some(glow) = &res.glow {
                    glow.stamp(&mut h);
                }
            }
        }
    }
    if any { h.finish().max(1) } else { 0 }
}

/// The backgrounds that fill `area` in this pass, back to front, to draw into a copy of it ([`crate::blur::OFFSCREEN`]).
pub(crate) fn again(device: &wgpu::Device, queue: &wgpu::Queue, resources: &mut egui_wgpu::CallbackResources, pipelines: &AgainPipelines, area: Rect, pass: u64) -> Vec<Again> {
    let Some(res) = resources.get_mut::<BackgroundResources>().filter(|r| r.painted_in == pass) else { return Vec::new() };
    let mut all = Vec::new();
    for (what, _) in res.painted.iter().filter(|(_, r)| fills(r, &area)) {
        match what {
            Some(id) => {
                let Some(shown) = res.shown.get_mut(id) else { continue };
                // The copy holds gamma-encoded colours.
                let Some(mut over) = shown.last_over else { continue };
                over.extra[0] = 0.0;
                let (uniforms, bind) = shown.again.get_or_insert_with(|| again_of(device, &pipelines.scene, bytemuck::bytes_of(&over), &shown.scene.output().create_view(&Default::default()), &res.sampler));
                queue.write_buffer(uniforms, 0, bytemuck::bytes_of(&over));
                all.push(Again { pipeline: pipelines.scene.clone(), bind: bind.clone() });
            }
            None => {
                if let Some(bind) = res.glow.as_mut().and_then(|g| g.again(device, queue, &pipelines.glow, &res.sampler)) {
                    all.push(Again { pipeline: pipelines.glow.clone(), bind });
                }
            }
        }
    }
    all
}

/// The uniforms and the bind group of one picture drawn again.
fn again_of(device: &wgpu::Device, pipeline: &wgpu::RenderPipeline, uniforms: &[u8], picture: &wgpu::TextureView, sampler: &wgpu::Sampler) -> (wgpu::Buffer, wgpu::BindGroup) {
    let buffer = egui_wgpu::buffer_init(device, &wgpu::util::BufferInitDescriptor {
        label: Some("orbiters background again"), // i18n: not shown (names a graphics debugger shows)
        contents: uniforms,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("orbiters background again"), // i18n: not shown (names a graphics debugger shows)
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(picture) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    });
    (buffer, bind)
}

/// Passes of the context after which what was not painted is given back.
const FORGET_AFTER: u64 = 4;

fn sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..Default::default()
    })
}

/// Asks for the pipelines of `scene` ahead of its first frame (a window's opening, batch 1230): made on their own thread as
/// when it first shows, `woken` when they are there. Whether the scene can be drawn now (or never will be: none, refused),
/// so that the window's first frame has its background rather than the background coming in a moment after.
pub fn ahead(device: &wgpu::Device, resources: &mut egui_wgpu::CallbackResources, scene: Scene, woken: impl FnOnce() + Send + 'static) -> bool {
    if scene == Scene::None {
        return true;
    }
    let Some(res) = resources.get_mut::<BackgroundResources>() else { return true };
    res.pipelines.of(device, scene, woken).is_some() || res.pipelines.refused(scene)
}

/// Room for the backgrounds of render targets of `format` (call once per renderer): nothing is compiled until one shows.
pub fn install(device: &wgpu::Device, format: wgpu::TextureFormat, msaa_samples: u32, resources: &mut egui_wgpu::CallbackResources) {
    let onto = Onto { format, samples: msaa_samples };
    let pipelines = Pipelines::new(onto, false);
    resources.insert(BackgroundResources { pipelines, onto, refused: Default::default(), verified: Default::default(), sampler: sampler(device), linear_target: format.is_srgb(), shown: HashMap::new(), glow: None, drawn: 0, painted: Vec::new(), painted_in: 0 });
}

/// Immediately releases every cached background scene render target (keeps compiled pipelines so restoring is instant).
/// Used when the window is minimized, occluded, or unfocused in VR. Returns how many scenes were released.
pub fn shed_all(resources: &mut egui_wgpu::CallbackResources) -> usize {
    let Some(res) = resources.get_mut::<BackgroundResources>() else { return 0 };
    let mut n = res.shown.len();
    res.shown.clear();
    res.shown.shrink_to_fit();
    if let Some(glow) = res.glow.as_mut() {
        if glow.release_target() {
            n += 1;
        }
    }
    n
}

/// Immediately releases background scene targets that were not painted on `current_pass` (e.g. the 9 preview tiles when
/// leaving Settings › Appearance, without waiting for idle passes). Returns how many scenes were released.
pub fn shed_unused(resources: &mut egui_wgpu::CallbackResources, current_pass: u64) -> usize {
    let Some(res) = resources.get_mut::<BackgroundResources>() else { return 0 };
    let before = res.shown.len();
    res.shown.retain(|_, s| s.pass >= current_pass);
    let mut freed = before - res.shown.len();
    if let Some(glow) = res.glow.as_mut() {
        if glow.pass() < current_pass && glow.release_target() {
            freed += 1;
        }
    }
    freed
}

/// A renderer whose every frame is kept (screenshots): scenes are there in the first frame that asks for them.
pub fn at_once(resources: &mut egui_wgpu::CallbackResources) {
    if let Some(res) = resources.get_mut::<BackgroundResources>() {
        res.pipelines.at_once = true;
    }
}

/// How many scene pictures were drawn, and how many backgrounds hold textures.
pub fn counts(resources: &egui_wgpu::CallbackResources) -> (u64, usize) {
    resources.get::<BackgroundResources>().map_or((0, 0), |r| (r.drawn, r.shown.len()))
}

/// A scene without an interface over it: the bench, and pictures to compare with the website's.
pub struct Alone {
    pipelines: Pipelines,
    sampler: wgpu::Sampler,
    scene: Option<Scenic>,
}

impl Alone {
    pub fn new(device: &wgpu::Device) -> Self {
        let onto = Onto { format: wgpu::TextureFormat::Rgba8Unorm, samples: 1 };
        Self { pipelines: Pipelines::new(onto, true), sampler: sampler(device), scene: None }
    }

    /// Encodes one picture of it at `css` points; the (RGBA8) texture it is in.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, backdrop: &Backdrop, time: Time, css: [f32; 2], ppp: f32) -> Option<wgpu::Texture> {
        if self.scene.as_ref().is_none_or(|s| !s.fits(backdrop.scene, css, ppp, false)) {
            let made = self.pipelines.of(device, backdrop.scene, || {})?;
            self.scene = Scenic::new(device, queue, made, &self.sampler, backdrop.scene, css, ppp, false);
        }
        let scene = self.scene.as_mut()?;
        scene.draw(queue, encoder, backdrop, time);
        Some(scene.output().clone())
    }
}

struct BackgroundCallback {
    id: Id,
    backdrop: Backdrop,
    time: Time,
    frame: i64,
    css: [f32; 2],
    ppp: f32,
    picture_tile: bool,
    opaque: bool,
    over: Over,
    pass: u64,
    rect: Rect,
    ctx: egui::Context,
}

impl BackgroundCallback {
    /// `None` while the scene's pipelines are being made.
    fn begin(&self, device: &wgpu::Device, queue: &wgpu::Queue, res: &mut BackgroundResources) -> Option<Shown> {
        let ctx = self.ctx.clone();
        let made = res.pipelines.of(device, self.backdrop.scene, move || ctx.request_repaint())?;
        let scene = Scenic::new(device, queue, made, &res.sampler, self.backdrop.scene, self.css, self.ppp, self.picture_tile)?;
        let uniforms = egui_wgpu::buffer_init(device, &wgpu::util::BufferInitDescriptor {
            label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
            contents: bytemuck::bytes_of(&self.over),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let view = scene.output().create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("orbiters background"), // i18n: not shown (names a graphics debugger shows)
            layout: &scene.composite()?.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&res.sampler) },
            ],
        });
        Some(Shown { scene, drawn: None, uniforms, last_over: None, bind, pass: self.pass, again: None })
    }
}

impl egui_wgpu::CallbackTrait for BackgroundCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        egui_encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(res) = resources.get_mut::<BackgroundResources>() else { return Vec::new() };
        res.shown.retain(|_, s| s.pass + FORGET_AFTER > self.pass);
        if res.refused.contains(&self.backdrop.scene) {
            res.shown.remove(&self.id);
            return Vec::new();
        }
        let kept = res.shown.remove(&self.id).filter(|s| s.scene.fits(self.backdrop.scene, self.css, self.ppp, self.picture_tile));
        let mut shown = match kept {
            Some(s) => s,
            None => match self.begin(device, queue, res) {
                Some(s) => s,
                None => return Vec::new(),
            },
        };
        shown.pass = self.pass;
        let mut drawn = Vec::new();
        if shown.drawn != Some((self.backdrop, self.frame)) {
            let guard = cfg!(test) || !res.verified.contains(&self.backdrop.scene);
            if guard {
                // First draw (or under test fault injection): in a command buffer of its own, watched: one the GPU refuses
                // is never submitted, and the window's frame, which egui records in another, stays whole.
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("orbiters background") }); // i18n: not shown (names a graphics debugger shows)
                let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
                let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
                shown.scene.draw(queue, &mut encoder, &self.backdrop, self.time);
                let commands = encoder.finish();
                let failed = [crate::offscreen::block_on(internal.pop()), crate::offscreen::block_on(validation.pop())].into_iter().flatten().next();
                #[cfg(test)]
                let failed = failed.or_else(|| test_failure(device, &shown.uniforms));
                if let Some(error) = failed {
                    note_refusal(self.backdrop.scene, &error);
                    res.refused.insert(self.backdrop.scene);
                    return Vec::new();
                }
                res.verified.insert(self.backdrop.scene);
                drawn.push(commands);
            } else {
                // Scene already validated on this device: record directly into egui's command encoder with zero error-scope sync.
                shown.scene.draw(queue, egui_encoder, &self.backdrop, self.time);
            }
            shown.drawn = Some((self.backdrop, self.frame));
            res.drawn += 1;
        }
        let mut over = self.over;
        over.extra[0] = if res.linear_target { 1.0 } else { 0.0 };
        if shown.last_over != Some(over) {
            queue.write_buffer(&shown.uniforms, 0, bytemuck::bytes_of(&over));
            shown.last_over = Some(over);
        }
        res.shown.insert(self.id, shown);
        if !self.picture_tile {
            res.painted(Some(self.id), self.rect, self.pass);
        }
        drawn
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let Some(res) = resources.get::<BackgroundResources>() else { return };
        let Some(shown) = res.shown.get(&self.id) else { return };
        let Some(composite) = (if self.opaque { shown.scene.composite_opaque() } else { shown.scene.composite() }) else { return };
        pass.set_pipeline(composite);
        pass.set_bind_group(0, &shown.bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
thread_local! {
    /// The next picture recorded on this thread is made to be refused (the guard's test).
    static FAIL_NEXT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A command the GPU refuses (a copy from a buffer that is not one to copy from), when [`FAIL_NEXT`] asks for one.
#[cfg(test)]
fn test_failure(device: &wgpu::Device, buffer: &wgpu::Buffer) -> Option<wgpu::Error> {
    if !FAIL_NEXT.with(|f| f.replace(false)) {
        return None;
    }
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_buffer_to_buffer(buffer, 0, buffer, 0, Some(16));
    drop(encoder.finish());
    crate::offscreen::block_on(scope.pop())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shader_parses_and_is_valid() {
        for (name, source) in scenes::sources() {
            let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&source)));
            let mut validator = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty());
            validator.validate(&module).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&source)));
        }
    }

    /// Batch 1232: the person's filter, at its default (the page's own dark at 30 %), is the picture's look of before; and
    /// whatever its colour and opacity over whatever picture, the words stay readable (the veil works out the rest).
    #[test]
    fn a_filter_of_ones_own_keeps_the_look_of_before_and_the_words_readable() {
        for tint in look::Tint::ALL {
            let tokens = look::Tokens::of(&look::Look { tint, accent: look::parse_hex("#b78aff").unwrap() });
            for peak in [Color32::WHITE, Color32::from_rgb(255, 230, 60), Color32::from_rgb(40, 120, 255), Color32::BLACK] {
                let before = under_peak(peak, PICTURE_OPACITY, &tokens);
                let now = under_filtered(peak, tokens.ink_950, 1.0 - PICTURE_OPACITY, &tokens);
                assert!((before.0 - now.0).abs() < 0.01, "{tint:?} {peak:?}: veil {} then {}", before.0, now.0);
                for filter in [tokens.ink_950, Color32::BLACK, Color32::WHITE, Color32::from_rgb(255, 214, 170), Color32::from_rgb(58, 34, 70)] {
                    for opacity in [0.0, 0.3, 0.6, 0.95] {
                        let (veil, ground) = under_filtered(peak, filter, opacity, &tokens);
                        assert!((0.0..=1.0).contains(&veil));
                        let t = tokens.over(ground);
                        for text in [t.fg, t.fg_2, t.fg_3] {
                            assert!(look::contrast(text, ground) >= look::AA - 0.02, "{tint:?} {peak:?} {filter:?} {opacity}: {:.2}", look::contrast(text, ground));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn scenes_have_the_website_s_ids_and_words_are_readable_over_each() {
        for s in Scene::ALL {
            assert_eq!(Scene::of_id(s.id()), Some(s));
            let b = Backdrop::of(s);
            for tint in look::Tint::ALL {
                for accent in ["#00da6d", "#b78aff", "#338ef7"] {
                    let tokens = look::Tokens::of(&look::Look { tint, accent: look::parse_hex(accent).unwrap() });
                    let (veil, ground) = b.under(&tokens);
                    if s == Scene::None {
                        assert_eq!(veil, 0.0);
                        continue;
                    }
                    // Bright colours get a darker veil, never an unreadable page.
                    let white = Backdrop { colors: [Color32::WHITE; 3], ..b };
                    let (darker, bright) = white.under(&tokens);
                    assert!(darker >= veil && darker < 0.9, "{s:?} {darker}");
                    for ground in [ground, bright] {
                        let t = tokens.over(ground);
                        for text in [t.fg, t.fg_2, t.fg_3, t.accent] {
                            assert!(look::contrast(text, ground) >= look::AA - 0.02, "{s:?} {tint:?} {accent}: {text:?} on {ground:?} is {:.2}", look::contrast(text, ground));
                        }
                        // A card lets a little of it through.
                        let card = look::over(crate::theme::alpha(t.ink_850, crate::theme::OVER_BACKGROUND_ALPHA), ground);
                        assert!(look::contrast(t.fg_3, card) >= look::AA, "{s:?} {tint:?}: {:.2} on a card", look::contrast(t.fg_3, card));
                    }
                }
            }
        }
        assert_eq!(Scene::of_id("starfield"), None);
    }

    /// A scene is drawn when its time moves on, its colours change or its size does, and not when the page over it draws
    /// again; what is no longer painted is given back. On the offscreen GPU (skipped without one).
    #[test]
    fn a_scene_is_drawn_only_when_it_moves_and_goes_when_it_is_not_painted() {
        let Ok(mut gpu) = crate::offscreen::Offscreen::new() else {
            eprintln!("no GPU adapter: skipped");
            return;
        };
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let textures = gpu.textures().clone();
        let mut t = 0.0;
        let mut run = |gpu: &mut crate::offscreen::Offscreen, w: f32, what: Option<(Backdrop, Time)>| {
            t += 0.01;
            let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, 120.0));
            let input = egui::RawInput { screen_rect: Some(rect), time: Some(t), ..Default::default() };
            let draw = |ui: &mut egui::Ui| {
                if let Some((b, at)) = what {
                    paint(ui.painter(), Id::unique("bg"), rect, &b, at, Laid::PAGE);
                }
            };
            let image = gpu.frame(&ctx, input, draw, true).expect("a frame").expect("its picture");
            (counts(&textures.read().callback_resources), image)
        };
        for scene in Scene::ALL.into_iter().skip(1) {
            let b = Backdrop::of(scene);
            let before = run(&mut gpu, 200.0, None).0 .0;
            let ((n, held), first) = run(&mut gpu, 200.0, Some((b, Time::moved(3.0))));
            assert_eq!((n - before, held), (1, 1), "{scene:?}");
            assert!(first.pixels.iter().any(|p| p.r() as u32 + p.g() as u32 + p.b() as u32 > 24), "{scene:?} draws something");
            assert_eq!(run(&mut gpu, 200.0, Some((b, Time::moved(3.001)))).0 .0, n, "{scene:?}: the page alone drew again");
            assert_eq!(run(&mut gpu, 200.0, Some((b, Time::moved(3.2)))).0 .0, n + 1, "{scene:?}: it moved");
            assert_eq!(run(&mut gpu, 200.0, Some((b, Time::STILL))).0 .0, n + 2);
            assert_eq!(run(&mut gpu, 200.0, Some((b, Time::STILL))).0 .0, n + 2, "{scene:?}: its still frame stands");
            assert_eq!(run(&mut gpu, 220.0, Some((b, Time::STILL))).0 .0, n + 3, "{scene:?}: another size");
            let other = Backdrop { colors: [Color32::from_rgb(8, 27, 39), Color32::from_rgb(36, 103, 121), Color32::from_rgb(69, 123, 104)], ..b };
            assert_eq!(run(&mut gpu, 220.0, Some((other, Time::STILL))).0 .0, n + 4, "{scene:?}: other colours");
        }
        for _ in 0..FORGET_AFTER {
            run(&mut gpu, 220.0, None);
        }
        // With no other background to look after it: tidied.
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(64.0, 64.0));
        let input = egui::RawInput { screen_rect: Some(rect), time: Some(99.0), ..Default::default() };
        gpu.frame(&ctx, input, |ui| tidy(ui.painter(), rect), true).expect("a frame");
        assert_eq!(counts(&textures.read().callback_resources).1, 0);
    }

    /// Public 0.3.11 (batch 1129 E round 3): DX12's compiler, optimizing as in a release build, refused Aero Shards' glass shader
    /// (FXC X4576), which a debug build's unoptimized compile and Vulkan both took: every picture of it threw the window's frame
    /// away (black frames). Here as the person's window draws: on the window's backend, on each GPU it may draw on (the
    /// integrated one and the graphics card), without debug flags. Every scene's pipelines are made without a refusal; then a
    /// window frame with each scene behind its page holds the page in every frame, the scene drawn and nothing refused, from
    /// its first picture (its pipelines made, its arrival) through its motion, its rest, its still frame and its waking. One
    /// device per GPU for both: D3D12 has one per adapter in a process, and one made again after another was dropped is lost.
    #[test]
    fn every_scene_compiles_and_every_frame_holds_the_page_on_every_window_gpu() {
        let gpus = crate::offscreen::Offscreen::every_window_gpu();
        if gpus.is_empty() {
            eprintln!("no GPU adapter: skipped");
            return;
        }
        for adapter in gpus {
            let name = adapter.get_info().name;
            let mut gpu = crate::offscreen::Offscreen::on(adapter).unwrap_or_else(|e| panic!("{name}: {e:#}"));
            for format in [wgpu::TextureFormat::Bgra8Unorm, wgpu::TextureFormat::Rgba8Unorm] {
                for scene in Scene::ALL.into_iter().skip(1) {
                    let made = scenes::Made::make(gpu.device(), scene, scenes::Onto { format, samples: 1 });
                    assert!(!made.refused(), "{scene:?} on {name} ({format:?}): its pipelines were refused (see the standard error)");
                }
            }
            let textures = gpu.textures().clone();
            for scene in Scene::ALL.into_iter().skip(1) {
                let ctx = egui::Context::default();
                crate::install(&ctx);
                let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 200.0));
                let page = Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(80.0, 40.0));
                let mark = Color32::from_rgb(0, 200, 90);
                let before = counts(&textures.read().callback_resources).0;
                for (k, time) in [Time::moved(0.0), Time::moved(0.05), Time::moved(1.0), Time::moved(3.0), Time::STILL, Time::STILL, Time::moved(3.2), Time::moved(3.3)].into_iter().enumerate() {
                    let input = egui::RawInput { screen_rect: Some(rect), time: Some(k as f64 * 0.05), ..Default::default() };
                    let image = gpu
                        .frame(&ctx, input, |ui| {
                            paint(ui.painter(), Id::unique("window-bg"), rect, &Backdrop::of(scene), time, Laid::PAGE);
                            ui.painter().rect_filled(page, 0.0, mark);
                        }, true)
                        .expect("a frame")
                        .expect("its picture");
                    let px = image.pixels[60 * image.size[0] + 80];
                    assert!(px.g() > 150 && px.r() < 40, "{scene:?} on {name}, frame {k}: the page is not in it ({px:?})");
                }
                let resources = &textures.read().callback_resources;
                assert!(refused(resources).is_empty(), "{scene:?} on {name}: refused {:?}", refused(resources));
                assert!(counts(resources).0 >= before + 4, "{scene:?} on {name}: drawn {} times", counts(resources).0 - before);
            }
        }
    }

    /// The guard: a picture of a scene the GPU refuses never reaches the window's frame (it is a command buffer of its own,
    /// not submitted), the page is drawn, and the scene is left out from then on.
    #[test]
    fn a_refused_picture_leaves_the_frame_whole_and_the_scene_out() {
        let Ok(mut gpu) = crate::offscreen::Offscreen::new() else {
            eprintln!("no GPU adapter: skipped");
            return;
        };
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let textures = gpu.textures().clone();
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 120.0));
        let mark = Color32::from_rgb(0, 200, 90);
        let frame = |gpu: &mut crate::offscreen::Offscreen, t: f64| {
            let input = egui::RawInput { screen_rect: Some(rect), time: Some(t), ..Default::default() };
            gpu.frame(&ctx, input, |ui| {
                paint(ui.painter(), Id::unique("guarded"), rect, &Backdrop::of(Scene::Grainient), Time::moved(t), Laid::PAGE);
                ui.painter().rect_filled(Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(40.0, 40.0)), 0.0, mark);
            }, true)
            .expect("a frame")
            .expect("its picture")
        };
        frame(&mut gpu, 1.0);
        FAIL_NEXT.with(|f| f.set(true));
        let image = frame(&mut gpu, 2.0);
        let px = image.pixels[30 * image.size[0] + 30];
        assert!(px.g() > 150 && px.r() < 40, "the page is in the frame: {px:?}");
        assert_eq!(refused(&textures.read().callback_resources), [Scene::Grainient]);
        assert_eq!(take_refused(), ["grainient"]);
        let drawn = counts(&textures.read().callback_resources).0;
        frame(&mut gpu, 3.0);
        assert_eq!(counts(&textures.read().callback_resources).0, drawn, "never drawn again");
    }
}
