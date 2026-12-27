//! A panel of glass over the window: a body with a rounded edge that bends what lies behind it, blurs it, dims it to a
//! brightness words can be read on, and catches the light along its rim. The profile's window is made of it
//! (`pages/launcher/modal.rs`); any window that opens over a page can be ([`panel`]).
//!
//! What lies behind is [`crate::backdrop`]'s copy of the window: the shapes of every layer under the panel's own, and the
//! background's own picture under them, drawn at half density and blurred in a pyramid. A page that stands still is neither
//! drawn nor blurred again: only the glass itself is painted. The copy is gathered when the pass ends ([`install`]), so that
//! what is laid out after the panel (the chat's bar) is behind it too, and given back in the first pass that has no panel.
//!
//! Drawn in two parts, so that a large panel costs little: its inside is flat and reads the blur straight (two samples a
//! pixel), and only a band along the outline goes through the lens, the parting of the colours and the rim ([`inside`]).
//!
//! Words stay readable over anything: whatever comes through is held under one luminance ([`Material::brightest`]), and the
//! window's words are drawn with the text colours that pass on it ([`Pane::tokens`]).
//!
//! Without a GPU to draw with (tests, the VR overlay's painter), in Optimized, or where the GPU does not keep up
//! ([`SLOW`]), the panel is the plain surface over a darkened page it was before. That is decided when it opens, for as long
//! as it is open.
//!
//! The optics (the distance and normal of a superellipse, the quarter-circle bevel that bends inwards near the outline with a
//! thin opposite ring, the parting of red and blue, the curve that maps brightness, the light on the rim) are ported from
//! rust-glass by Mohammad Amara (https://github.com/MasterKPG/rust-glass, `crates/rust-glass/src/gpu/glass.wgsl` and
//! `common.wgsl`, commit a78cf8ddbeeaf3081851a874dc2c3fa1b2b5f2d9), Copyright (c) 2026 Mohammad Amara, under the MIT licence
//! (it is offered under MIT or Apache-2.0); see `THIRD_PARTY_NOTICES.md`.

use crate::backdrop::{self, Backdrop, BackdropCallback, BackdropResources, Composite, Look, Under};
use crate::blur::Textures;
use crate::{look, paint, theme, widgets};
use egui::layers::ShapeIdx;
use egui::{pos2, vec2, Color32, Context, Id, LayerId, Painter, Pos2, Rect, Shape};
use egui_wgpu::wgpu;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

/// What the glass is like. Lengths in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// How far the edge bends what is behind it inwards, and how wide the curved edge is.
    pub refraction: f32,
    pub depth: f32,
    /// The thin ring at the very outline that bends the other way: how far, how wide.
    pub outer: f32,
    pub outer_depth: f32,
    /// How far red and blue part, as a share of the bend.
    pub dispersion: f32,
    /// The blur's sigma inside, and the share of it left at the outline (the rim of glass is clearer than its body).
    pub blur: f32,
    pub clear: f32,
    /// What black and white behind it turn into (0 to 1, gamma-encoded), and how fast brightness rises from the first.
    pub low: f32,
    pub high: f32,
    pub slope: f32,
    /// How strongly the colours behind come through (the brighter they are, the less).
    pub saturation: f32,
    /// How much of the surface's own colour is in it.
    pub tint: f32,
    /// The light along the rim: how strong, the share of it that is there on every side, how wide.
    pub rim: f32,
    pub rim_base: f32,
    pub rim_width: f32,
    /// The light that gathers inside the edge away from the light.
    pub glow: f32,
    /// The grey nothing in the body is brighter than: words are read on it.
    pub brightest: u8,
    /// The page around it: how blurred (sigma), how much darker.
    pub page_blur: f32,
    pub page_dim: f32,
}

impl Material {
    /// A large panel to read in.
    pub const PANEL: Material = Material {
        refraction: 34.0,
        depth: 26.0,
        outer: 4.0,
        outer_depth: 5.0,
        dispersion: 0.10,
        blur: 34.0,
        clear: 0.12,
        low: 0.072,
        high: 0.34,
        slope: 0.66,
        saturation: 0.95,
        tint: 0.15,
        rim: 0.6,
        rim_base: 0.34,
        rim_width: 0.8,
        glow: 0.10,
        brightest: 0x31,
        page_blur: 3.0,
        page_dim: 0.42,
    };

    /// More of the page comes through.
    pub const CLEAR: Material = Material { blur: 14.0, clear: 0.2, high: 0.38, slope: 0.8, saturation: 1.05, tint: 0.08, brightest: 0x36, page_blur: 2.0, page_dim: 0.36, ..Material::PANEL };

    /// Less of it does: closer to the plain surface.
    pub const FROSTED: Material = Material { blur: 48.0, clear: 0.3, high: 0.27, slope: 0.42, saturation: 0.75, tint: 0.4, brightest: 0x2c, page_blur: 6.0, page_dim: 0.5, ..Material::PANEL };

    /// The luminance (WCAG) nothing in the body exceeds.
    fn ceiling(&self) -> f32 {
        look::luminance(Color32::from_gray(self.brightest))
    }

    /// The brightest a body of it can be (with the step its grain adds).
    #[cfg(test)]
    fn most(&self) -> Color32 {
        Color32::from_gray(self.brightest.saturating_add(1))
    }

    /// The ground the words' colours are chosen on: that, under the faint white of a cell in it.
    fn ground(&self) -> Color32 {
        look::over(theme::white(CELL), Color32::from_gray(self.brightest.saturating_add(1)))
    }

    /// Points from the outline within which the edge is drawn; further in, the body is flat.
    fn reach(&self) -> f32 {
        self.depth.max(self.outer_depth).max(GLOW_REACH)
    }
}

/// How white a cell with words in it may be on glass, for its fainter words to pass there.
pub const CELL: f32 = 0.035;

/// How far inside the outline its light reaches, in points.
const GLOW_REACH: f32 = 34.0;

/// Milliseconds the copy and its blurs may take the GPU, for the panel to be glass at its next opening.
pub const SLOW: f32 = 7.0;

/// How often what moves by itself behind the glass (a moving background, a video) is taken up at most.
const GROUND_EVERY: Duration = Duration::from_millis(33);
/// The same of a page whose own shapes change (a little sooner, so that a page and a background that both move are taken up
/// together instead of in turns).
pub(crate) const PAGE_EVERY: Duration = Duration::from_millis(30);

/// Parts of one panel drawn in a pass (its body, what fades what scrolls at its ends, a face's ring).
const PARTS: usize = 16;
/// Apart enough for the uniforms' dynamic offset anywhere.
const STRIDE: u64 = 256;

/// Another way of drawing every glass, to measure or to look at (the bench, pictures); nothing of it is ever on otherwise.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Study {
    /// The plain surface, as where there is no glass.
    pub solid: bool,
    pub material: Option<Material>,
    /// What moves behind stands still in the glass.
    pub hold: bool,
    /// The body's inside is left out: what a cheaper way of drawing it could save at most.
    pub hollow: bool,
    /// Glass however slow it is.
    pub always: bool,
}

impl Study {
    /// From words with commas between: `solid`, `clear`, `panel` or `frosted`, then `one-colour` (nothing parts), `sharp-page`
    /// (the page around it dims alone), `hold`, `hollow`, `always`.
    pub fn parse(words: &str) -> Option<Self> {
        let mut s = Study::default();
        for w in words.split(',').filter(|w| !w.is_empty()) {
            let m = s.material.unwrap_or(Material::PANEL);
            match w {
                "solid" => s.solid = true,
                "panel" => s.material = Some(Material::PANEL),
                "clear" => s.material = Some(Material::CLEAR),
                "frosted" => s.material = Some(Material::FROSTED),
                "one-colour" => s.material = Some(Material { dispersion: 0.0, ..m }),
                "sharp-page" => s.material = Some(Material { page_blur: 0.0, ..m }),
                "hold" => s.hold = true,
                "hollow" => s.hollow = true,
                "always" => s.always = true,
                _ => return None,
            }
        }
        Some(s)
    }
}

static STUDY: RwLock<Study> = RwLock::new(Study { solid: false, material: None, hold: false, hollow: false, always: false });

pub fn study(study: Study) {
    if let Ok(mut s) = STUDY.write() {
        *s = study;
    }
}

fn studied() -> Study {
    STUDY.read().map(|s| *s).unwrap_or_default()
}

/// [`GROUND_EVERY`], for [`crate::backdrop`].
pub(crate) fn ground_every() -> Duration {
    if studied().hold { Duration::MAX } else { GROUND_EVERY }
}

/// A panel as it was drawn in this pass, to draw more of the same material over what lies in it.
#[derive(Clone)]
pub enum Pane {
    /// The plain surface.
    Solid,
    Glass(Arc<Lit>),
}

/// One panel of glass in this pass.
pub struct Lit {
    id: Id,
    area: Rect,
    body: Body,
    inside: Rect,
    material: Material,
    parts: AtomicUsize,
}

/// Its outline, in pixels of the area.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Body {
    rect: Rect,
    radius: f32,
    ppp: f32,
    /// How much of the lens there is (a panel that is still small has a thinner edge).
    lens: f32,
}

/// What the plain panel dims the page by, and its shadow.
const PLAIN_DIM: f32 = 0.55;

/// Paints a panel that covers `rect` (squircle corners of `radius`, [`theme::squircle`]) over the page: the page around it in
/// `area` blurred and darkened, the panel's shadow, the panel. `open` is how far it has opened, 0 to 1 (a spring may go a
/// little past). `id` keep it stable; `painter` paints on the panel's own layer, over all it lies on.
///
/// `textures`: the window's renderer, `None` where nothing is drawn with it.
#[allow(clippy::too_many_arguments)]
pub fn panel(painter: &Painter, id: Id, textures: Option<&Textures>, area: Rect, rect: Rect, radius: f32, open: f32, material: &Material) -> Pane {
    let ctx = painter.ctx();
    let study = studied();
    let material = study.material.unwrap_or(*material);
    let shown = open.clamp(0.0, 1.0);
    let ppp = ctx.pixels_per_point();
    let snap = |p: Pos2| pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp);
    let area = Rect::from_min_max(snap(area.min), snap(area.max));
    let glass = textures.filter(|_| area.is_positive() && rect.is_positive()).filter(|t| is_glass(ctx, id, t, area, &study));
    let shadow = |k: f32| paint::shadow(painter, rect, radius * 0.5, vec2(0.0, 24.0), 60.0, -10.0, theme::black(k * shown));
    let Some(textures) = glass else {
        painter.rect_filled(area, 0.0, theme::black(PLAIN_DIM * shown));
        shadow(0.55);
        if crate::retro::on() {
            crate::retro::window(painter, rect, radius * 0.5, theme::surface_strong());
        } else {
            widgets::frame(painter, rect, radius * 0.5, theme::surface_strong());
            paint::stroke_squircle(painter, rect, radius, theme::hairline());
        }
        return Pane::Solid;
    };

    let placeholder = painter.add(Shape::Noop);
    let body = Body::of(rect, area, radius, ppp, &material);
    let inside = inside(&body, &material);
    // It comes out of what was pressed and goes back into it.
    let alpha = (shown / 0.12).clamp(0.0, 1.0);
    let page = Look { strength: shown, blur: material.page_blur, dim: material.page_dim, focus: rect, radius: radius * 0.5, reach: 1.0, far: 1.0, base: theme::ink_950() };
    let hole = if alpha >= 1.0 { inside } else { Rect::NOTHING };
    with(ctx, |all| {
        all.wanted.push(Wanted { id, layer: painter.layer_id(), placeholder, clip: painter.clip_rect(), textures: textures.clone(), area, page, hole });
    });
    shadow(0.6);
    let lit = Arc::new(Lit { id, area, body, inside, material, parts: AtomicUsize::new(0) });
    lit.add(painter, Part::Body { hollow: study.hollow }, alpha);
    Pane::Glass(lit)
}

impl Pane {
    pub fn is_glass(&self) -> bool {
        matches!(self, Pane::Glass(_))
    }

    /// The colours to draw the panel's words with: those that pass on its brightest ground.
    pub fn tokens(&self) -> look::Tokens {
        let own = theme::tokens();
        match self {
            Pane::Solid => own,
            Pane::Glass(lit) => {
                let ground = lit.material.ground();
                let mut t = own.over(ground);
                // (The faintest step carries no words: it keeps its distance from the step above it.)
                let lift = look::luminance(t.fg_3) / look::luminance(own.fg_3).max(1e-3);
                if lift > 1.0 {
                    t.fg_4 = theme::mix(own.fg_4, t.fg_3, ((lift - 1.0) * 0.35).min(0.5));
                }
                t
            }
        }
    }

    /// The panel's own material over what scrolls in `rect`: none of it at the height `from`, all of it at `to`, times
    /// `strength`. Its outline is the panel's. On the plain surface that is its colour, cut to `points`.
    pub fn fade(&self, painter: &Painter, rect: Rect, from: f32, to: f32, strength: f32, points: &[Pos2]) {
        let strength = strength.clamp(0.0, 1.0);
        if strength <= 0.0 || !rect.is_positive() {
            return;
        }
        if let Pane::Glass(lit) = self {
            if lit.add(painter, Part::Band { rect, from, to }, strength * painter.opacity()) {
                return;
            }
        }
        let ink = theme::surface_strong();
        paint::fill_convex(painter, points, |at| theme::alpha(ink, strength * ((at.y - from) / (to - from)).clamp(0.0, 1.0)));
    }

    /// A disc of the panel's material (what separates a round picture from what it lies on).
    pub fn disc(&self, painter: &Painter, centre: Pos2, radius: f32) {
        if let Pane::Glass(lit) = self {
            if lit.add(painter, Part::Disc { centre, radius }, painter.opacity()) {
                return;
            }
        }
        painter.circle_filled(centre, radius, theme::surface_strong());
    }

    /// The line along the plain panel's outline, over what lies in it. (Glass has its rim.)
    pub fn outline(&self, painter: &Painter, rect: Rect, radius: f32) {
        if !self.is_glass() {
            paint::stroke_squircle(painter, rect, radius, theme::hairline());
        }
    }
}

enum Part {
    Body { hollow: bool },
    Band { rect: Rect, from: f32, to: f32 },
    Disc { centre: Pos2, radius: f32 },
}

impl Lit {
    /// False when there is no room for another part.
    fn add(&self, painter: &Painter, part: Part, alpha: f32) -> bool {
        let slot = self.parts.fetch_add(1, Ordering::Relaxed);
        if slot >= PARTS {
            return false;
        }
        let ppp = self.body.ppp;
        let px = |p: Pos2| (p - self.area.min) * ppp;
        let corners = |r: Rect| { let (a, b) = (px(r.min), px(r.max)); [a.x, a.y, b.x, b.y] };
        let mut uniforms = Uniforms::of(&self.body, &self.material, self.area, self.inside, alpha);
        let what = match part {
            Part::Body { hollow } => if hollow { What::Hollow } else { What::Body },
            Part::Band { rect, from, to } => {
                uniforms.part = corners(rect);
                uniforms.ramp = [(from - self.area.top()) * ppp, (to - self.area.top()) * ppp, 0.0, 0.0];
                What::Part
            }
            Part::Disc { centre, radius } => {
                let r = Rect::from_center_size(centre, egui::Vec2::splat(2.0 * radius));
                uniforms.part = corners(r.expand(1.0 / ppp));
                uniforms.ramp = [0.0, 0.0, radius * ppp, 0.0];
                What::Part
            }
        };
        painter.add(egui_wgpu::Callback::new_paint_callback(self.area, GlassCallback { id: self.id, slot, uniforms, what }));
        true
    }
}

impl Body {
    fn of(rect: Rect, area: Rect, radius: f32, ppp: f32, material: &Material) -> Self {
        let r = rect.translate(-area.min.to_vec2());
        let half = rect.size().min_elem() * 0.5;
        Self { rect: Rect::from_min_max((r.min.to_vec2() * ppp).to_pos2(), (r.max.to_vec2() * ppp).to_pos2()), radius: radius * ppp, ppp, lens: (half / (material.reach() * 1.6)).clamp(0.05, 1.0) }
    }

    /// The signed distance to the outline (as the shader's `outline`).
    #[cfg(test)]
    fn distance(&self, p: Pos2) -> f32 {
        let half = self.rect.size() * 0.5;
        let r = self.radius.min(half.min_elem()).max(0.001);
        let q = (p - self.rect.center()).abs() - (half - egui::Vec2::splat(r));
        if q.x > 0.0 && q.y > 0.0 {
            let u = q / r;
            let c = vec2(u.x.powi(3), u.y.powi(3));
            let s = c.x * u.x + c.y * u.y;
            let l = s.sqrt().sqrt();
            return (l - 1.0) / (c * (l / s) / r).length().max(1e-5);
        }
        (q.x - r).max(q.y - r)
    }
}

/// The part of the body where it is flat, in whole pixels of the area: nothing of the edge reaches it, corners included.
/// Empty when the panel is too small to have one.
fn inside(body: &Body, material: &Material) -> Rect {
    let reach = material.reach() * body.ppp;
    let half = body.rect.size().min_elem() * 0.5;
    let radius = body.radius.min(half);
    // On the diagonal the outline lies (1 - 2^(-1/4)) of the radius inside its box, on each axis.
    let corner = radius * (1.0 - 0.5f32.powf(0.25)) + reach * std::f32::consts::FRAC_1_SQRT_2;
    let inset = reach.max(corner) + 1.0;
    let r = body.rect.shrink(inset);
    let r = Rect::from_min_max(r.min.ceil(), r.max.floor());
    if r.width() < 32.0 || r.height() < 32.0 { Rect::NOTHING } else { r }
}

/// A panel to give its page's copy when the pass ends.
struct Wanted {
    id: Id,
    layer: LayerId,
    placeholder: ShapeIdx,
    clip: Rect,
    textures: Textures,
    area: Rect,
    page: Look,
    hole: Rect,
}

/// A panel that is open: whether it is glass, and what gives its textures back.
struct Open {
    id: Id,
    glass: bool,
    textures: Textures,
    pass: u64,
}

#[derive(Default)]
struct All {
    wanted: Vec<Wanted>,
    open: Vec<Open>,
}

fn with<R>(ctx: &Context, f: impl FnOnce(&mut All) -> R) -> R {
    let all = ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<All>>>(Id::unique("orbiters-glass")).clone());
    let mut all = all.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f(&mut all)
}

/// Whether the panel `id` is glass: decided in its first pass, and kept while it is open.
fn is_glass(ctx: &Context, id: Id, textures: &Textures, area: Rect, study: &Study) -> bool {
    let pass = ctx.cumulative_pass_nr();
    let known = with(ctx, |all| {
        all.open.iter_mut().find(|o| o.id == id).map(|o| {
            o.pass = pass;
            o.glass
        })
    });
    if let Some(glass) = known {
        return glass;
    }
    let glass = !study.solid && crate::looks::now().frames == crate::looks::Fill::Glass && !crate::is_optimized() && hooked(ctx) && ready(textures) && (study.always || !slow(textures, area, ctx.pixels_per_point()));
    with(ctx, |all| all.open.push(Open { id, glass, textures: textures.clone(), pass }));
    glass
}

/// Whether the copy of `area` and its blurs would take this GPU too long, by what the last ones took.
fn slow(textures: &Textures, area: Rect, ppp: f32) -> bool {
    let ([w, h], _) = backdrop::copied(area, ppp);
    textures.read().callback_resources.get::<BackdropResources>().and_then(|r| r.meter.expected((w * h) as f32)).is_some_and(|ms| ms > SLOW)
}

/// What the copy and its blurs took the GPU the last time they were made, in milliseconds (where it has a clock).
pub fn took(textures: &Textures) -> Option<[f32; 2]> {
    textures.read().callback_resources.get::<BackdropResources>().and_then(|r| r.meter.last())
}

/// How many copies of a page were drawn and blurred since the start (tests, the bench).
pub fn made(textures: &Textures) -> u64 {
    textures.read().callback_resources.get::<BackdropResources>().map_or(0, |r| r.copies)
}

fn hooked(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(Id::unique("orbiters-glass-hooked"))).unwrap_or(false)
}

/// Gathers what lies behind each panel when a pass ends (once per context, [`crate::install`]).
pub fn install(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("orbiters-glass-hooked"), true));
    ctx.on_end_pass("orbiters-glass", Arc::new(|ui: &mut egui::Ui| finish(&ui.ctx().clone())));
}

/// The layers under `layer`, back to front, whole.
fn below(ctx: &Context, layer: LayerId) -> Vec<(LayerId, ShapeIdx)> {
    let whole = |l: LayerId| (l, ShapeIdx(0));
    let mut all = vec![whole(LayerId::background())];
    ctx.memory(|m| all.extend(m.layer_ids().take_while(|l| *l != layer).filter(|l| *l != LayerId::background()).map(whole)));
    all
}

fn finish(ctx: &Context) {
    let pass = ctx.cumulative_pass_nr();
    let (wanted, closed) = with(ctx, |all| {
        let closed: Vec<Open> = all.open.extract_if(.., |o| o.pass != pass).collect();
        (std::mem::take(&mut all.wanted), closed)
    });
    for o in closed.into_iter().filter(|o| o.glass) {
        backdrop::release(&o.textures, o.id);
    }
    let ppp = ctx.pixels_per_point();
    for w in wanted {
        let (size, low) = backdrop::copied(w.area, ppp);
        let layers = below(ctx, w.layer);
        let content = Under { layers: &layers, area: w.area, low, size, base: w.page.base, waits: true }.gather_anyway(ctx, &w.textures, w.id);
        let full = [(w.area.width() * ppp).round(), (w.area.height() * ppp).round()];
        let hole = if w.hole.is_positive() { [w.hole.min.x, w.hole.min.y, w.hole.max.x, w.hole.max.y] } else { [0.0; 4] };
        let composite = Composite::of(&w.page, w.area, ppp, full).around(hole);
        let callback = BackdropCallback { id: w.id, content, area: w.area, size, composite, pass, now: ctx.input(|i| i.time), ground: true, around: true };
        ctx.graphics_mut(|g| g.entry(w.layer).set(w.placeholder, w.clip, egui_wgpu::Callback::new_paint_callback(w.area, callback).into()));
    }
}

/// The pipelines, made on a thread of their own the first time they are asked for: a window that opens meanwhile is plain.
struct GlassResources {
    format: wgpu::TextureFormat,
    samples: u32,
    device: wgpu::Device,
    made: Arc<OnceLock<Pipelines>>,
    asked: bool,
    at_once: bool,
}

struct Pipelines {
    around: wgpu::RenderPipeline,
    edge: wgpu::RenderPipeline,
    inside: wgpu::RenderPipeline,
    part: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    again: crate::background::AgainPipelines,
}

/// Room for the glass of a renderer (once per renderer): nothing is compiled until a page that opens one asks ([`ahead`]).
pub fn install_wgpu(device: &wgpu::Device, format: wgpu::TextureFormat, msaa_samples: u32, resources: &mut egui_wgpu::CallbackResources) {
    resources.insert(GlassResources { format, samples: msaa_samples.max(1), device: device.clone(), made: Arc::default(), asked: false, at_once: false });
}

/// Has the pipelines made, for a page from which a panel of glass can open: they are there when it does. Costs nothing once
/// they are.
pub fn ahead(textures: &Textures) {
    if textures.read().callback_resources.get::<GlassResources>().is_none_or(|g| g.asked || g.at_once) {
        return;
    }
    if let Some(make) = maker(textures) {
        let _ = std::thread::Builder::new().name("orbiters-glass".into()).spawn(make);
    }
}

/// A renderer whose every frame is kept (pictures, the bench): the glass is there in the first frame that asks for it.
pub fn at_once(resources: &mut egui_wgpu::CallbackResources) {
    if let Some(g) = resources.get_mut::<GlassResources>() {
        g.at_once = true;
    }
}

fn maker(textures: &Textures) -> Option<impl FnOnce() + Send + 'static> {
    let mut renderer = textures.write();
    let layout = renderer.callback_resources.get::<BackdropResources>()?.composite_layout.clone();
    let g = renderer.callback_resources.get_mut::<GlassResources>()?;
    g.asked = true;
    let (device, format, samples, made) = (g.device.clone(), g.format, g.samples, g.made.clone());
    Some(move || {
        made.get_or_init(|| Pipelines::new(&device, format, samples, &layout));
    })
}

fn ready(textures: &Textures) -> bool {
    let (there, at_once) = textures.read().callback_resources.get::<GlassResources>().map_or((false, false), |g| (g.made.get().is_some(), g.at_once));
    if there {
        return true;
    }
    if at_once {
        if let Some(make) = maker(textures) {
            make();
        }
        return true;
    }
    ahead(textures);
    false
}

/// What draws the page around a panel ([`Composite::around`]).
pub(crate) fn around(resources: &egui_wgpu::CallbackResources) -> Option<&wgpu::RenderPipeline> {
    resources.get::<GlassResources>()?.made.get().map(|p| &p.around)
}

/// The backgrounds behind the glass over `area`, to draw into its copy.
pub(crate) fn ground(device: &wgpu::Device, queue: &wgpu::Queue, resources: &mut egui_wgpu::CallbackResources, area: Rect, pass: u64) -> Vec<crate::background::Again> {
    let Some(made) = resources.get::<GlassResources>().map(|g| g.made.clone()) else { return Vec::new() };
    let Some(pipelines) = made.get() else { return Vec::new() };
    crate::background::again(device, queue, resources, &pipelines.again, area, pass)
}

impl Pipelines {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, samples: u32, behind: &wgpu::BindGroupLayout) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("orbiters glass"), // i18n: not shown (names a graphics debugger shows)
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Uniforms>() as u64) },
                count: None,
            }],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("orbiters glass"), source: wgpu::ShaderSource::Wgsl(source().into()) }); // i18n: not shown (names a graphics debugger shows)
        let laid = |groups: &[Option<&wgpu::BindGroupLayout>]| device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("orbiters glass"), bind_group_layouts: groups, immediate_size: 0 }); // i18n: not shown (names a graphics debugger shows)
        let (page, whole) = (laid(&[Some(behind)]), laid(&[Some(behind), Some(&layout)]));
        let pipeline = |whole: &wgpu::PipelineLayout, vertex: &str, fragment: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("orbiters glass"), // i18n: not shown (names a graphics debugger shows)
                layout: Some(whole),
                vertex: wgpu::VertexState { module: &module, entry_point: Some(vertex), buffers: &[], compilation_options: Default::default() },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
                depth_stencil: None,
                multisample: wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            around: pipeline(&page, "vs_around", "fs_composite"),
            edge: pipeline(&whole, "vs_edge", "fs_edge"),
            inside: pipeline(&whole, "vs_inside", "fs_inside"),
            part: pipeline(&whole, "vs_part", "fs_part"),
            again: crate::background::AgainPipelines::new(device),
            layout,
        }
    }
}

/// The uniforms of one part (see the shader's `G`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    frame: [f32; 4],
    body: [f32; 4],
    lens: [f32; 4],
    outer: [f32; 4],
    tone: [f32; 4],
    tint: [f32; 4],
    rim: [f32; 4],
    light: [f32; 4],
    inside: [f32; 4],
    part: [f32; 4],
    ramp: [f32; 4],
}

impl Uniforms {
    fn of(body: &Body, m: &Material, area: Rect, inside: Rect, alpha: f32) -> Self {
        let ppp = body.ppp;
        let (centre, half) = (body.rect.center(), body.rect.size() * 0.5);
        let k = body.lens * ppp;
        let ink = theme::surface_strong();
        let [r, g, b] = [ink.r(), ink.g(), ink.b()].map(|c| c as f32 / 255.0);
        // From above, a little from the left.
        let light = vec2(-0.42, -0.91).normalized();
        Self {
            frame: [(area.width() * ppp).round(), (area.height() * ppp).round(), ppp, alpha.clamp(0.0, 1.0)],
            body: [centre.x, centre.y, half.x, half.y],
            lens: [body.radius, m.depth * k, m.refraction * k, m.dispersion],
            outer: [m.outer * k, m.outer_depth * k, m.blur * ppp * backdrop::DENSITY, m.clear],
            tone: [m.low, m.high, m.slope, m.saturation],
            tint: [r, g, b, m.tint],
            rim: [m.rim, m.rim_base, m.rim_width * ppp, m.glow],
            light: [light.x, light.y, m.ceiling(), GLOW_REACH * k],
            inside: if inside.is_positive() { [inside.min.x, inside.min.y, inside.max.x, inside.max.y] } else { [0.0; 4] },
            part: [0.0; 4],
            ramp: [0.0; 4],
        }
    }
}

/// A panel's parts on the GPU, kept with its page's copy.
pub(crate) struct Drawn {
    uniforms: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    Body,
    Hollow,
    Part,
}

struct GlassCallback {
    id: Id,
    slot: usize,
    uniforms: Uniforms,
    what: What,
}

impl egui_wgpu::CallbackTrait for GlassCallback {
    fn prepare(&self, device: &wgpu::Device, queue: &wgpu::Queue, _: &egui_wgpu::ScreenDescriptor, _: &mut wgpu::CommandEncoder, resources: &mut egui_wgpu::CallbackResources) -> Vec<wgpu::CommandBuffer> {
        let Some(made) = resources.get::<GlassResources>().map(|g| g.made.clone()) else { return Vec::new() };
        let Some(pipelines) = made.get() else { return Vec::new() };
        // (Its page's copy is prepared before it: it lies under it.)
        let Some(backdrop) = resources.get_mut::<BackdropResources>().and_then(|r| r.backdrops.get_mut(&self.id)) else { return Vec::new() };
        let drawn = backdrop.glass.get_or_insert_with(|| {
            let uniforms = device.create_buffer(&wgpu::BufferDescriptor { label: Some("orbiters glass"), size: STRIDE * PARTS as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }); // i18n: not shown (names a graphics debugger shows)
            let one = wgpu::BufferBinding { buffer: &uniforms, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<Uniforms>() as u64) };
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("orbiters glass"), layout: &pipelines.layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(one) }] }); // i18n: not shown (names a graphics debugger shows)
            Drawn { uniforms, bind }
        });
        queue.write_buffer(&drawn.uniforms, STRIDE * self.slot as u64, bytemuck::bytes_of(&self.uniforms));
        Vec::new()
    }

    fn paint(&self, _: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let Some(pipelines) = resources.get::<GlassResources>().and_then(|g| g.made.get()) else { return };
        let Some(backdrop) = resources.get::<BackdropResources>().and_then(|r| r.backdrops.get(&self.id)) else { return };
        let (Some(reads), Some(drawn)) = (Backdrop::reads(backdrop), &backdrop.glass) else { return };
        pass.set_bind_group(0, reads, &[]);
        pass.set_bind_group(1, &drawn.bind, &[(STRIDE * self.slot as u64) as u32]);
        if self.what == What::Part {
            pass.set_pipeline(&pipelines.part);
            pass.draw(0..4, 0..1);
            return;
        }
        pass.set_pipeline(&pipelines.edge);
        pass.draw(0..10, 0..1);
        if self.what == What::Body && self.uniforms.inside[2] > self.uniforms.inside[0] {
            pass.set_pipeline(&pipelines.inside);
            pass.draw(0..4, 0..1);
        }
    }
}

fn source() -> String {
    backdrop::shader(GLASS)
}

/// After [`crate::backdrop`]'s own (its uniforms, its blurs).
const GLASS: &str = include_str!("glass.wgsl");

#[cfg(test)]
#[path = "glass_tests.rs"]
mod tests;
