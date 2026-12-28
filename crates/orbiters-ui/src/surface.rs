//! What the window's frames and elements are made of ([`crate::looks::Fill`]; Settings, Appearance; batch 1247).
//!
//! **What shines through.** Behind a page there is one thing, the window's own background (a scene, a person's picture, the
//! glow), so everything on the page reads *one* blurred copy of it, a picture in the renderer that egui's own triangles are
//! drawn with: a list of a hundred cards of glass costs their triangles and not a pass each. It is made from
//! [`crate::backdrop`]'s copy at a quarter of the window's density, in the colours of [`crate::glass`] (its brightness mapped,
//! nothing brighter than words allow), twice: blurred for a body, and nearly sharp for the edge of glass. It is made again only when
//! the background moved, and only while something drawn asks for it; given back when nothing does. Being triangles, such a
//! surface is copied, blurred and faded by whatever does so with a page. What opens *over* a page (a window, a drawer) has
//! the page behind it: [`crate::glass::panel`].
//!
//! **Frames** are asked for by who draws them ([`pane`], [`crate::glass::window`]). **Elements** are not: a page draws its
//! cards, rows, buttons, fields and chips as ever, and what lies in the background of one is told by its colour and by what
//! it lies on when the pass ends ([`elements`]): a step of the theme's inks, or a faint white, with rounded corners.
//! Colours that mean something, dark washes over pictures and pictures themselves stay. One level shines through: what lies in a
//! frame, in a card or in anything that hides what is behind it is a faint light on that, which stays readable however deep.
//!
//! **On a page's fixed head** there is more behind an element than the window's background: what scrolls under the head. Its blur
//! ([`crate::blur::under`]) is drawn over the background in a second picture, laid out as the first, and what sits on the head is
//! drawn with that one ([`OnHead`]); so a search field shows what passes under it as the page beside it does.
//!
//! **A see-through window** ([`crate::see_through`]) has nothing behind its page that could be read: a surface is then its own colour over the
//! page's ground, as opaque as words need, with its edge, its line and its shadow ([`crate::glass`]' `veil`).

use crate::backdrop::{self, BackdropCallback, BackdropResources, Composite, Look, Under};
use crate::blur::Textures;
use crate::glass::{self, Material, Pane};
use crate::looks::{self, Corners, Fill};
use crate::{look, paint, theme};
use egui::epaint::{Mesh, RectShape, TextureId, Vertex, WHITE_UV};
use egui::layers::ShapeIdx;
use egui::{pos2, vec2, Color32, Context, Id, LayerId, Painter, Pos2, Rect, Shape, Vec2};
use egui_wgpu::wgpu;
use std::sync::{Arc, LazyLock, Mutex};

/// The copy is drawn at this fraction of the window's density: everything it is for is blurred.
const DENSITY: f32 = 0.25;
/// The blur (points) of the copy an edge of glass is drawn with.
const CLEAR: f32 = 4.0;
/// A surface that was plain because the glass was not there yet turns into it over this long, in seconds.
const COMES: f64 = 0.25;
/// Passes nothing asked for the picture, after which it is given back.
const FORGET_AFTER: u64 = 3;
/// The same of the picture for what sits on heads: a page is scrolled in bursts.
const FORGET_HEADS_AFTER: u64 = 120;

pub(crate) fn ground_id() -> Id {
    Id::unique("orbiters-ground")
}

#[derive(Default)]
struct State {
    textures: Option<Textures>,
    /// The background of this pass: where, and the place kept for the callback that copies it (all before it is the background).
    ground: Option<(Rect, ShapeIdx, u64)>,
    asked: Option<u64>,
    held: Option<(TextureId, [u32; 2])>,
    since: Option<f64>,
    /// The picture for what sits on a fixed head: which, when it was last asked for, and the bands it is asked for in this pass.
    heads: Option<(TextureId, [u32; 2])>,
    heads_asked: u64,
    on_heads: Vec<Rect>,
    /// What was drawn in this pass that the elements' look has to know.
    drawn: Vec<Drawn>,
}

/// Something drawn by our own helpers in this pass.
struct Drawn {
    layer: LayerId,
    at: usize,
    rect: Rect,
    what: What,
}

enum What {
    /// A rounded surface (its quarter circle's radius, its colour, how much of it the painter lets show).
    Filled { radius: f32, color: Color32, opacity: f32 },
    /// A frame: what lies in it is on it.
    Frame,
    /// A drawing of surfaces, which are none: all in it stays as it is.
    Drawing,
    /// The blur of a page's fixed head, over what the layer drew from this shape on ([`crate::blur::under`]).
    Head { from: usize },
}

fn with<R>(ctx: &Context, f: impl FnOnce(&mut State) -> R) -> R {
    let state = ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<State>>>(Id::unique("orbiters-surface")).clone());
    let mut state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f(&mut state)
}

/// The renderer this context's windows are drawn with: without it every surface is the plain one.
pub fn set_textures(ctx: &Context, textures: &Textures) {
    with(ctx, |s| {
        if s.textures.is_none() {
            s.textures = Some(textures.clone());
        }
    });
}

pub(crate) fn textures(ctx: &Context) -> Option<Textures> {
    with(ctx, |s| s.textures.clone())
}

/// All that lies in the background layer so far is the window's background, and fills `area`. Call it once a pass, before the page.
pub fn ground(painter: &Painter, area: Rect) {
    let ctx = painter.ctx();
    if painter.layer_id() != LayerId::background() || !with(ctx, |s| s.textures.is_some()) {
        return;
    }
    let ppp = ctx.pixels_per_point();
    let snap = |p: Pos2| pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp);
    let area = Rect::from_min_max(snap(area.min), snap(area.max));
    let at = painter.add(Shape::Noop);
    let pass = ctx.cumulative_pass_nr();
    with(ctx, |s| s.ground = Some((area, at, pass)));
}

/// The blurred background, to draw with.
#[derive(Clone, Copy, Debug)]
pub struct Behind {
    texture: TextureId,
    area: Rect,
    /// How much of it there is by now (it comes over the plain surface).
    k: f32,
    /// Nothing is behind the window that could be shown: this over it instead.
    veil: Option<Color32>,
}

/// Which of the two copies.
#[derive(Clone, Copy, PartialEq)]
enum Which {
    Body,
    Clear,
}

impl Behind {
    /// Where the background at `p` is in the picture: the upper half is the body's copy, the lower one the edge's.
    fn uv(&self, p: Pos2, copy: Which) -> Pos2 {
        let q = (p - self.area.min) / self.area.size();
        // (A bilinear read stays within its half.)
        let v = q.y.clamp(0.0, 1.0) * 0.496 + 0.002;
        pos2(q.x.clamp(0.0, 1.0), if copy == Which::Body { v } else { v + 0.5 })
    }

    /// The body's material inside the convex outline `points`, as much of it as `at` says for a height.
    pub(crate) fn fade(&self, points: &[Pos2], at: impl Fn(f32) -> f32) -> Shape {
        if let Some(veil) = self.veil {
            return Shape::mesh(paint::convex_mesh(points, |p| veil.gamma_multiply(at(p.y) * self.k), 0.5));
        }
        let mut mesh = paint::convex_mesh(points, |p| theme::alpha(Color32::WHITE, at(p.y) * self.k), 0.5);
        mesh.texture_id = self.texture;
        mesh.vertices.iter_mut().for_each(|v| v.uv = self.uv(v.pos, Which::Body));
        Shape::mesh(mesh)
    }
}

/// The blurred background in this pass; `None` where there is none to have (Optimized, no graphics card, one that is too slow,
/// the glass still being made).
pub(crate) fn behind(ctx: &Context) -> Option<Behind> {
    if crate::is_optimized() || glass::studied().solid {
        return None;
    }
    let pass = ctx.cumulative_pass_nr();
    if let Some(veil) = glass::veil() {
        return Some(Behind { texture: TextureId::default(), area: ctx.content_rect(), k: 1.0, veil: Some(veil) });
    }
    let (textures, area) = with(ctx, |s| Some((s.textures.clone()?, s.ground.filter(|g| g.2 == pass)?.0)))?;
    let ppp = ctx.pixels_per_point();
    if !area.is_positive() || !glass::can(ctx, &textures) || glass::slow(&textures, backdrop::copied(area, ppp, DENSITY).0) {
        return None;
    }
    let (size, _) = backdrop::copied(area, ppp, DENSITY);
    let held = with(ctx, |s| s.held);
    let texture = match held {
        Some((id, of)) if of == size => id,
        _ => {
            let id = glass::toned(&textures, size, held.map(|h| h.0), glass::Of::Ground)?;
            with(ctx, |s| s.held = Some((id, size)));
            id
        }
    };
    let now = ctx.input(|i| i.time);
    let since = with(ctx, |s| {
        s.asked = Some(pass);
        *s.since.get_or_insert(now)
    });
    let k = if glass::is_at_once(&textures) { 1.0 } else { ((now - since) / COMES).clamp(0.0, 1.0) as f32 };
    if k < 1.0 {
        ctx.request_repaint();
    }
    Some(Behind { texture, area, k, veil: None })
}

/// The same for what sits on a page's fixed head: the background with what passes under the head over it.
fn behind_heads(ctx: &Context, ground: &Behind) -> Option<Behind> {
    if ground.veil.is_some() {
        return None;
    }
    let textures = textures(ctx)?;
    let (size, _) = backdrop::copied(ground.area, ctx.pixels_per_point(), DENSITY);
    let held = with(ctx, |s| s.heads);
    let texture = match held {
        Some((id, of)) if of == size => id,
        _ => {
            let id = glass::toned(&textures, size, held.map(|h| h.0), glass::Of::Heads)?;
            with(ctx, |s| s.heads = Some((id, size)));
            id
        }
    };
    let pass = ctx.cumulative_pass_nr();
    with(ctx, |s| s.heads_asked = pass);
    Some(Behind { texture, ..*ground })
}

/// What [`crate::glass::tone_head`] draws a head's part of that picture from: where it is, and in what.
pub(crate) struct OnHead {
    pub band: Rect,
    pub area: Rect,
    /// The blurs of the background under it, in pixels of its copy.
    pub blurs: [f32; 2],
    pub material: Material,
}

/// That, where something on the head `band` is drawn with it in this pass ([`elements`] is done).
pub(crate) fn on_head(ctx: &Context, band: Rect) -> Option<OnHead> {
    let area = with(ctx, |s| s.on_heads.contains(&band).then_some(s.ground?.0))?;
    let (_, low) = backdrop::copied(area, ctx.pixels_per_point(), DENSITY);
    let material = glass::material();
    Some(OnHead { band, area, blurs: [material.blur, CLEAR].map(|b| b * low), material })
}

/// Whether surfaces can be made of what is behind them in this window, now or in a moment (what Settings says beside the choices).
pub fn shines_through(ctx: &Context) -> bool {
    let Some(textures) = textures(ctx) else { return false };
    let area = ctx.content_rect();
    !crate::is_optimized() && !glass::slow(&textures, backdrop::copied(area, ctx.pixels_per_point(), DENSITY).0)
}

/// Gives back the picture (a window put away).
pub fn shed(ctx: &Context) {
    let (held, heads, textures) = with(ctx, |s| {
        s.since = None;
        (s.held.take(), s.heads.take(), s.textures.clone())
    });
    let Some(textures) = textures else { return };
    if held.is_some() {
        backdrop::release(&textures, ground_id());
    }
    held.into_iter().chain(heads).for_each(|(id, _)| glass::toned_away(&textures, id));
}

/// Has the background copied where something of this pass is drawn with it ([`glass::install`]'s hook, after [`elements`]).
pub(crate) fn finish(ctx: &Context) {
    let pass = ctx.cumulative_pass_nr();
    let (ground, asked, textures) = with(ctx, |s| {
        s.drawn.clear();
        (s.ground, s.asked, s.textures.clone())
    });
    let Some(textures) = textures else { return };
    let unasked = with(ctx, |s| if s.heads_asked + FORGET_HEADS_AFTER < pass { s.heads.take() } else { None });
    if let Some((id, _)) = unasked {
        glass::toned_away(&textures, id);
    }
    let Some((area, at, _)) = ground.filter(|g| g.2 == pass && asked == Some(pass)) else {
        if asked.is_some_and(|a| a + FORGET_AFTER < pass) {
            with(ctx, |s| s.asked = None);
            shed(ctx);
        }
        return;
    };
    let ppp = ctx.pixels_per_point();
    let (size, low) = backdrop::copied(area, ppp, DENSITY);
    let layer = LayerId::background();
    let page = Look { strength: 0.0, blur: 0.0, dim: 0.0, focus: Rect::NOTHING, radius: 0.0, reach: 1.0, far: 0.0, base: theme::ink_950() };
    let content = Under { layers: &[(layer, 0..at.0)], area, low, size, base: page.base, waits: true, stand_ins: &[] }.gather_anyway(ctx, &textures, ground_id());
    let inner = BackdropCallback { id: ground_id(), content, area, size, composite: Composite::of(&page, area, ppp, [1.0, 1.0]), pass, now: ctx.input(|i| i.time), ground: true, every: glass::ground_every(), around: false };
    let material = glass::material();
    let callback = GroundCallback { inner, blurs: [material.blur, CLEAR].map(|b| b * low), material, ctx: ctx.clone() };
    ctx.graphics_mut(|g| g.entry(layer).set(at, area, egui_wgpu::Callback::new_paint_callback(area, callback).into()));
}

/// Copies the background and tones its two blurs into the picture surfaces are drawn with. Paints nothing itself.
struct GroundCallback {
    inner: BackdropCallback,
    blurs: [f32; 2],
    material: Material,
    ctx: Context,
}

impl egui_wgpu::CallbackTrait for GroundCallback {
    fn prepare(&self, device: &wgpu::Device, queue: &wgpu::Queue, screen: &egui_wgpu::ScreenDescriptor, encoder: &mut wgpu::CommandEncoder, resources: &mut egui_wgpu::CallbackResources) -> Vec<wgpu::CommandBuffer> {
        let commands = self.inner.prepare(device, queue, screen, encoder, resources);
        let made = resources.get::<BackdropResources>().and_then(|r| r.backdrops.get(&self.inner.id)).map_or(0, |b| b.made);
        if glass::tone(device, queue, encoder, resources, self.inner.id, made, self.blurs, &self.material) {
            // (What copied the page in this pass saw an empty one.)
            self.ctx.request_repaint();
        }
        commands
    }

    fn paint(&self, _: egui::PaintCallbackInfo, _: &mut wgpu::RenderPass<'static>, _: &egui_wgpu::CallbackResources) {}
}

// ---------------------------------------------------------------------------------------------------- frames

/// A frame that is part of a page (the friends list, a project's cards), `radius` as for a quarter circle, in the frames'
/// look; `usual` is its colour where frames are drawn as ever. What is drawn in it is drawn in [`Pane::tokens`]. Its hairline is
/// the caller's as ever ([`Pane::outline`]).
pub fn pane(painter: &Painter, rect: Rect, radius: f32, usual: Color32) -> Pane {
    let at = painter.add(Shape::Noop);
    framed(painter, at, rect, radius, usual, true)
}

/// [`pane`] in the place kept for it before what lies on it was drawn; that is drawn in [`words`]. A picture may lie on it up to its
/// edge: the edge's line is drawn over that, by [`Pane::outline`].
pub fn pane_at(painter: &Painter, at: ShapeIdx, rect: Rect, radius: f32, usual: Color32) -> Pane {
    framed(painter, at, rect, radius, usual, false)
}

fn framed(painter: &Painter, at: ShapeIdx, rect: Rect, radius: f32, usual: Color32, lined: bool) -> Pane {
    let fill = looks::now().frames;
    let ctx = painter.ctx();
    if crate::retro::on() {
        // (A box, whose corners and line are said where the pass ends.)
        painter.set(at, Shape::rect_filled(rect, theme::radius(radius), usual));
        return Pane::Plain { fill: usual, lined: false };
    }
    let behind = matches!(fill, Fill::Glass | Fill::Translucent).then(|| behind(ctx)).flatten();
    let plain = match fill {
        Fill::Transparent => usual,
        _ => opaque(usual),
    };
    let ppp = ctx.pixels_per_point();
    let mut parts = Vec::with_capacity(2);
    if behind.is_none_or(|b| b.k < 1.0) {
        parts.push(Shape::mesh(paint::squircle_mesh(rect, theme::squircle(radius), plain, 1.0 / ppp)));
    }
    if let Some(b) = behind.filter(|_| painter.clip_rect().intersects(rect.expand(2.0))) {
        parts.push(body(rect, radius, looks::corners(), fill, &b, Size::Frame, lined, ppp));
    }
    painter.set(at, if parts.len() == 1 { parts.remove(0) } else { Shape::Vec(parts) });
    if looks::now().elements != Fill::Transparent {
        with(ctx, |s| s.drawn.push(Drawn { layer: painter.layer_id(), at: at.0, rect, what: What::Frame }));
    }
    match behind {
        Some(behind) => Pane::Behind { behind, glass: fill == Fill::Glass, material: glass::material(), owed: (!lined).then_some(radius) },
        None => Pane::Plain { fill: plain, lined: false },
    }
}

/// The line of light along the edge of a frame of glass, over all that lies on it ([`pane_at`]).
pub(crate) fn edge(rect: Rect, radius: f32, b: &Behind, ppp: f32) -> Shape {
    let m = glass::material();
    Shape::mesh(rim(&Rings::new(rect, radius, looks::corners(), Size::Frame), m.rim, m.rim_base, b.k, ppp))
}

/// The colours of the words in the frames of a page ([`pane`]), before one is drawn.
pub fn words(ctx: &Context) -> look::Tokens {
    let shines = matches!(looks::now().frames, Fill::Glass | Fill::Translucent) && behind(ctx).is_some();
    if shines { glass::words_on(glass::material().ground()) } else { theme::tokens() }
}

/// Says that what is drawn next inside `rect` lies in a frame.
pub(crate) fn note_frame(painter: &Painter, rect: Rect) {
    if looks::now().elements != Fill::Transparent {
        note(painter, rect, What::Frame);
    }
}

/// `c` with nothing shining through: over the page's own dark.
pub(crate) fn opaque(c: Color32) -> Color32 {
    if c.a() == 255 { c } else { look::over(c, theme::ink_950()) }
}

/// What is drawn next inside `rect` is a drawing of cards and buttons (a palette's tile, a website's card), not some of the
/// window's own.
pub fn drawing(painter: &Painter, rect: Rect) {
    if looks::now().elements != Fill::Transparent {
        note(painter, rect, What::Drawing);
    }
}

fn note(painter: &Painter, rect: Rect, what: What) {
    let at = painter.add(Shape::Noop).0;
    with(painter.ctx(), |s| s.drawn.push(Drawn { layer: painter.layer_id(), at, rect, what }));
}

/// [`paint::fill_squircle`]'s: a surface drawn by one of our own helpers, which may be an element (`at`: its shape).
pub(crate) fn filled(painter: &Painter, at: ShapeIdx, rect: Rect, radius: f32, color: Color32) {
    if looks::now().elements != Fill::Transparent {
        with(painter.ctx(), |s| s.drawn.push(Drawn { layer: painter.layer_id(), at: at.0, rect, what: What::Filled { radius, color, opacity: painter.opacity() } }));
    }
}

/// The band of a page's fixed head, which hides what was drawn `from` there on: what scrolls under it is no ground for what
/// sits on it. Returns the place kept for the band's own shape.
pub(crate) fn head(painter: &Painter, band: Rect, from: ShapeIdx) -> ShapeIdx {
    let at = painter.add(Shape::Noop);
    if looks::now().elements != Fill::Transparent {
        with(painter.ctx(), |s| s.drawn.push(Drawn { layer: painter.layer_id(), at: at.0, rect: band, what: What::Head { from: from.0 } }));
    }
    at
}

/// A frame that lies over what it does not hold (the playground's bar, over its blocks): nothing shines through it, whatever is
/// chosen, and what lies on it is an element in a frame. Drawn as [`crate::widgets::frame`] otherwise.
pub fn cover(painter: &Painter, rect: Rect, radius: f32, color: Color32) {
    let at = painter.add(Shape::Noop);
    cover_at(painter, at, rect, radius, color);
}

/// [`cover`] in the place kept for it before what lies on it was drawn.
pub fn cover_at(painter: &Painter, at: ShapeIdx, rect: Rect, radius: f32, color: Color32) {
    crate::widgets::frame_at(painter, at, rect, radius, covering(color));
    if looks::now().elements != Fill::Transparent {
        with(painter.ctx(), |s| {
            if let Some(d) = s.drawn.iter_mut().rev().find(|d| d.at == at.0 && d.layer == painter.layer_id()) {
                d.what = What::Frame;
            }
        });
    }
}

/// [`cover`] for one drawn with egui's corners (a pill, a tip).
pub fn cover_rounded(painter: &Painter, rect: Rect, radius: f32, color: Color32) {
    let at = painter.rect_filled(rect, theme::radius(radius), covering(color));
    if looks::now().elements != Fill::Transparent {
        with(painter.ctx(), |s| s.drawn.push(Drawn { layer: painter.layer_id(), at: at.0, rect, what: What::Frame }));
    }
}

fn covering(c: Color32) -> Color32 {
    if looks::now().elements == Fill::Transparent { c } else { opaque(c) }
}

// ---------------------------------------------------------------------------------------------------- the material, in triangles

#[derive(Clone, Copy, PartialEq)]
enum Size {
    Frame,
    Element,
}

/// An element's line of light beside a frame's.
const SMALLER: f32 = 0.62;

/// The points of a quarter of a curve, from one side to the other: how far along each side's outward way from the corner's centre (of
/// its radius), and the way out there. Every surface of a frame has four of them for each of its rings: they are worked out once.
type Curve = Vec<[f32; 4]>;

fn curve(corners: Corners, steps: usize) -> Curve {
    (0..=steps)
        .map(|s| {
            let a = std::f32::consts::FRAC_PI_2 * s as f32 / steps as f32;
            let (c, d) = (a.cos().max(0.0), a.sin().max(0.0));
            if corners == Corners::Rounded {
                return [c, d, c, d];
            }
            let (u, v) = (c.sqrt(), d.sqrt());
            let way = vec2(u.powi(3), v.powi(3)).normalized();
            [u, v, way.x, way.y]
        })
        .collect()
}

/// The steps of a frame's corners and of an element's.
const STEPS: [usize; 2] = [10, 6];

fn curve_of(corners: Corners, steps: usize) -> &'static Curve {
    static ALL: LazyLock<[Curve; 4]> = LazyLock::new(|| [curve(Corners::Rounded, STEPS[0]), curve(Corners::Rounded, STEPS[1]), curve(Corners::Squircle, STEPS[0]), curve(Corners::Squircle, STEPS[1])]);
    &ALL[if corners == Corners::Rounded { 0 } else { 2 } + usize::from(steps != STEPS[0])]
}

/// Rings around a shape, each further in: the points of each, and the way out at each point.
struct Rings {
    corners: Corners,
    rect: Rect,
    radius: f32,
    steps: usize,
}

impl Rings {
    fn new(rect: Rect, radius: f32, corners: Corners, size: Size) -> Self {
        let limit = rect.size().min_elem().max(0.0) * 0.5;
        let r = match corners {
            Corners::Squircle => theme::squircle(radius).min(limit),
            c => looks::reach(c, radius, limit),
        };
        Self { corners, rect, radius: r, steps: STEPS[usize::from(size == Size::Element)] }
    }

    /// The outline `inset` further in, clockwise from the top left, with the outward normal of each point: always as many. A
    /// point where two straight sides meet is there twice, once for each.
    fn at(&self, inset: f32, out: &mut Vec<(Pos2, Vec2)>) {
        out.clear();
        let rect = self.rect.shrink(inset.min(self.rect.size().min_elem() * 0.5 - 0.01));
        let corners = [(rect.left_top(), vec2(-1.0, -1.0)), (rect.right_top(), vec2(1.0, -1.0)), (rect.right_bottom(), vec2(1.0, 1.0)), (rect.left_bottom(), vec2(-1.0, 1.0))];
        let limit = rect.size().min_elem().max(0.0) * 0.5;
        for (i, (corner, outward)) in corners.into_iter().enumerate() {
            // The side come from, the side gone to (clockwise).
            let (first, last) = if i % 2 == 0 { (vec2(outward.x, 0.0), vec2(0.0, outward.y)) } else { (vec2(0.0, outward.y), vec2(outward.x, 0.0)) };
            // (On the first side the corner starts `r` away along the second's way in, and the other way round.)
            let along = |r: f32, a: f32, b: f32| corner - (last * (a * r)) - (first * (b * r));
            match self.corners {
                Corners::Squircle | Corners::Rounded => {
                    let r = (self.radius - inset).clamp(0.0, limit);
                    let centre = corner - outward * r;
                    out.extend(curve_of(self.corners, self.steps).iter().map(|[u, v, c, d]| (centre + (first * *u + last * *v) * r, first * *c + last * *d)));
                }
                Corners::Bevel => {
                    let r = (self.radius - inset * (2.0 - std::f32::consts::SQRT_2)).max(0.0);
                    let cut = outward.normalized();
                    out.extend([(along(r, 1.0, 0.0), first), (along(r, 1.0, 0.0), cut), (along(r, 0.0, 1.0), cut), (along(r, 0.0, 1.0), last)]);
                }
                Corners::Rabbet => {
                    let r = self.radius.min(limit);
                    let (a, b, c) = (along(r, 1.0, 0.0), along(r, 1.0, 1.0), along(r, 0.0, 1.0));
                    out.extend([(a, first), (a, last), (b, last), (b, first), (c, first), (c, last)]);
                }
                Corners::Sharp => out.extend([(corner, first), (corner, last)]),
            }
        }
    }
}

/// How far the edge of glass looks outwards (positive) or inwards from `depth` points inside: [`glass`]'s lens, `k` times as large.
fn bend(m: &Material, depth: f32, k: f32) -> f32 {
    let bevel = |t: f32| {
        let u = 1.0 - t.clamp(0.0, 1.0);
        1.0 - (1.0 - u * u).max(0.0).sqrt()
    };
    k * (m.outer * bevel(depth / (m.outer_depth * k)) - m.refraction * bevel(depth / (m.depth * k)))
}

/// Towards the light (as the panels').
fn light() -> Vec2 {
    vec2(-0.42, -0.91).normalized()
}

fn shaded(p: Pos2, uv: Pos2, a: f32) -> Vertex {
    Vertex { pos: p, uv, color: theme::alpha(Color32::WHITE, a) }
}

/// Joins two rings of vertices, `n` each, the first starting at `a`, the second at `b`.
fn join(mesh: &mut Mesh, a: u32, b: u32, n: u32) {
    for i in 0..n {
        let j = (i + 1) % n;
        mesh.indices.extend_from_slice(&[a + i, a + j, b + i, a + j, b + j, b + i]);
    }
}

/// A surface of what is behind it: blurred, and, of glass, bent and clearer along the edge, with its light. `lined`: and the line of
/// light on its outline.
#[allow(clippy::too_many_arguments)]
fn body(rect: Rect, radius: f32, corners: Corners, fill: Fill, b: &Behind, size: Size, lined: bool, ppp: f32) -> Shape {
    let m = glass::material();
    let rings = Rings::new(rect, radius, corners, size);
    let half = rect.size().min_elem() * 0.5;
    let glass = fill == Fill::Glass;
    // A small one has as much less of an edge.
    let k = if size == Size::Frame { (half / (m.depth * 1.6)).clamp(0.2, 1.0) } else { (half / (m.depth * 1.6)).clamp(0.12, 0.45) };
    let light = |parts: &mut Vec<Shape>| {
        if size == Size::Frame {
            parts.push(Shape::mesh(gathered(&rings, &m, k, b.k)));
        }
        if lined {
            parts.push(Shape::mesh(rim(&rings, if size == Size::Frame { m.rim } else { m.rim * SMALLER }, m.rim_base, b.k, ppp)));
        }
    };
    if let Some(veil) = b.veil {
        let mut parts = vec![flat(rect, radius, corners, veil.gamma_multiply(b.k), ppp)];
        if glass {
            light(&mut parts);
        }
        return Shape::Vec(parts);
    }
    let feather = 0.5 / ppp;
    let mut mesh = Mesh::with_texture(b.texture);
    let mut ring = Vec::new();
    let depths: Vec<f32> = match (glass, size) {
        (false, _) => vec![feather],
        (true, Size::Frame) => [0.0, 0.05, 0.12, 0.22, 0.36, 0.56, 1.0].iter().map(|d| feather + d * m.depth * k).collect(),
        (true, Size::Element) => [0.0, 0.12, 0.34, 1.0].iter().map(|d| feather + d * m.depth * k).collect(),
    };
    // Its outside, where it fades over a pixel, then each ring inwards.
    let mut last: Option<u32> = None;
    let mut n = 0;
    for (i, depth) in std::iter::once(-feather).chain(depths.iter().copied()).enumerate() {
        rings.at(depth, &mut ring);
        n = ring.len() as u32;
        let shift = if glass { bend(&m, depth.max(0.0), k) } else { 0.0 };
        let base = mesh.vertices.len() as u32;
        mesh.vertices.extend(ring.iter().map(|(p, way)| shaded(*p, b.uv(*p + *way * shift, Which::Body), if i == 0 { 0.0 } else { b.k })));
        if let Some(from) = last {
            join(&mut mesh, from, base, n);
        }
        last = Some(base);
    }
    // The flat inside, from its middle: a notched corner is seen whole from there too.
    let base = last.unwrap_or(0);
    let centre = mesh.vertices.len() as u32;
    mesh.vertices.push(shaded(rect.center(), b.uv(rect.center(), Which::Body), b.k));
    for i in 0..n {
        mesh.indices.extend_from_slice(&[centre, base + i, base + (i + 1) % n]);
    }
    if !glass {
        return Shape::mesh(mesh);
    }
    // The edge is clearer than the body: the other copy over it, fading inwards.
    let mut last: Option<u32> = None;
    for (i, depth) in std::iter::once(-feather).chain(depths.iter().copied()).enumerate() {
        rings.at(depth, &mut ring);
        let shift = bend(&m, depth.max(0.0), k);
        let clear = if i == 0 { 0.0 } else { (1.0 - m.clear) * (1.0 - depth / (m.depth * k + feather)).clamp(0.0, 1.0) * b.k };
        let base = mesh.vertices.len() as u32;
        mesh.vertices.extend(ring.iter().map(|(p, way)| shaded(*p, b.uv(*p + *way * shift, Which::Clear), clear)));
        if let Some(from) = last {
            join(&mut mesh, from, base, n);
        }
        last = Some(base);
    }
    let mut parts = vec![Shape::mesh(mesh)];
    light(&mut parts);
    Shape::Vec(parts)
}

/// The light that gathers inside the edge away from the light, and the shade inside the other one.
fn gathered(rings: &Rings, m: &Material, k: f32, shown: f32) -> Mesh {
    let mut mesh = Mesh::default();
    let mut ring = Vec::new();
    let mut last: Option<u32> = None;
    for step in 0..5 {
        let t = step as f32 / 4.0;
        rings.at(t * glass::GLOW_REACH * k + 0.5, &mut ring);
        let e = (1.0 - t * t * (3.0 - 2.0 * t)).powi(2);
        let base = mesh.vertices.len() as u32;
        mesh.vertices.extend(ring.iter().map(|(p, way)| {
            let facing = way.dot(light());
            let color = if facing < 0.0 { theme::white(m.glow * e * -facing * shown) } else { theme::black(0.16 * e * facing * shown) };
            Vertex { pos: *p, uv: WHITE_UV, color }
        }));
        if let Some(from) = last {
            join(&mut mesh, from, base, ring.len() as u32);
        }
        last = Some(base);
    }
    mesh
}

/// The line of light along the outline, brightest towards the light and opposite it.
fn rim(rings: &Rings, strength: f32, everywhere: f32, shown: f32, ppp: f32) -> Mesh {
    let mut mesh = Mesh::default();
    let mut ring = Vec::new();
    let mut last: Option<u32> = None;
    // (How much of the light each point has: the same in every ring.)
    let mut lit: Vec<f32> = Vec::new();
    let px = 1.0 / ppp;
    for (depth, a) in [(-0.5 * px, 0.0), (0.5 * px, 1.0), (1.0f32.max(px), 0.55), (2.2f32.max(2.0 * px), 0.0)] {
        rings.at(depth, &mut ring);
        if lit.is_empty() {
            let light = light();
            lit.extend(ring.iter().map(|(_, way)| {
                let facing = way.dot(light);
                let way = (facing.max(0.0).powf(1.6) + (-facing).max(0.0).powf(1.2)).min(1.0);
                strength * (everywhere + (1.0 - everywhere) * way) * shown
            }));
        }
        let base = mesh.vertices.len() as u32;
        mesh.vertices.extend(ring.iter().zip(&lit).map(|((p, _), lit)| Vertex { pos: *p, uv: WHITE_UV, color: if a > 0.0 { theme::white(lit * a) } else { Color32::TRANSPARENT } }));
        if let Some(from) = last {
            join(&mut mesh, from, base, ring.len() as u32);
        }
        last = Some(base);
    }
    mesh
}

// ---------------------------------------------------------------------------------------------------- elements

/// How much lighter than the page an ink is, as a faint white over it: what tells a card from the page and a button from a card
/// keeps doing so on anything.
fn step(color: Color32) -> f32 {
    let light = |c: Color32| (0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32) / 255.0;
    let page = light(theme::ink_950());
    ((light(opaque(color)) - page) / (1.0 - page)).clamp(0.0, 0.16)
}

/// [`step`] of a card.
const CARD: f32 = 0.045;

/// The most that one on a card is lighter than it: faint words on a field stay readable.
const ON_A_CARD: f32 = 0.1;

/// What `color` has of a hue beside the theme's own (a flow's first block has some of the accent): `color` without it, and it
/// alone, to be added to what is drawn.
fn hue(color: Color32) -> Option<(Color32, Color32)> {
    let apart = |c: Color32| {
        let least = c.r().min(c.g()).min(c.b());
        [c.r() - least, c.g() - least, c.b() - least]
    };
    let c = opaque(color);
    let (its, own) = (apart(c), apart(theme::ink_800()));
    let more: [u8; 3] = std::array::from_fn(|i| its[i].saturating_sub(own[i]));
    let [r, g, b] = more;
    (r.max(g).max(b) >= 8).then(|| (Color32::from_rgb(c.r() - r, c.g() - g, c.b() - b), Color32::from_rgba_premultiplied(r, g, b, 0)))
}

/// What a colour is where an element's background is looked for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ink {
    /// A step of the theme's inks, more or less opaque; how much of it shows (it may be fading in).
    Step,
    /// A faint white, or a faint grey (a mark that says nothing special).
    White,
    /// A colour that means something, a dark wash, a bright white: left as it is.
    Other,
}

fn ink(color: Color32) -> Ink {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    if a < 2 {
        Ink::Other
    } else if (least >= 0xd0 || least >= 0xa0 && most - least <= 0x18) && a <= 64 {
        Ink::White
    // (A tint's inks have a little of its hue.)
    } else if (0x0f..=0x62).contains(&most) && most - least <= 0x34 {
        Ink::Step
    } else {
        Ink::Other
    }
}

/// A colour that means something laid thinly over what is behind it (a warning's card, a chosen chip): a surface like the others, in
/// that colour. Not one that hides it, nor a dark wash, nor a light.
fn is_tint(color: Color32) -> bool {
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    (2..200).contains(&a) && most > 0x40 && most - least > 0x18
}

/// Such a colour over the brightest a surface can be, as much of it as leaves words readable.
fn tint(color: Color32, m: &Material) -> Color32 {
    let ground = m.ground();
    let words = glass::words_on(ground).fg_2;
    let mut c = color;
    while c.a() > 4 && look::contrast(words, look::over(c, ground)) < look::AA {
        c = c.gamma_multiply(0.86);
    }
    c
}

/// How much of a surface's ground there is where `opacity` of it shows: a button that cannot be pressed is as whole as the others, its
/// words and its colour are fainter; what comes in or goes has it a little sooner than its words.
fn ground_of(opacity: f32) -> f32 {
    (opacity / 0.4).clamp(0.0, 1.0)
}

/// What an element may lie on.
struct Base {
    rect: Rect,
    /// A picture: dark and light washes over it are the picture's.
    picture: bool,
    /// Of glass: its corners, and how much of it shows. A picture on it that reaches its edge has the edge's line over it.
    glass: Option<(f32, Corners, f32)>,
}

impl Base {
    fn of(rect: Rect, picture: bool) -> Self {
        Self { rect, picture, glass: None }
    }
}

/// A fixed head in this layer.
struct Head {
    band: Rect,
    /// The shapes it hides.
    hides: std::ops::Range<usize>,
    /// Something passes under it, and something on it shows that.
    passing: bool,
    shown: bool,
}

/// What shines through elements: the window's background, and that with what passes under the heads.
struct Through {
    ground: Option<Behind>,
    heads: Option<Behind>,
}

/// All that the elements of a layer may lie on, as far as it is drawn.
#[derive(Default)]
struct Grounds {
    /// Each with the index of its shape.
    all: Vec<(usize, Base)>,
    heads: Vec<Head>,
    /// The shape that is looked at.
    at: usize,
}

impl Grounds {
    fn push(&mut self, base: Base) {
        self.all.push((self.at, base));
    }

    /// What `rect` lies on: the last one drawn that holds it, and that no head's blur lies over there.
    fn under(&self, rect: Rect) -> Option<&Base> {
        let hidden = |at: usize| self.heads.iter().any(|h| h.hides.contains(&at) && crate::blur::overlap(h.band, rect));
        self.all.iter().rev().find(|(at, b)| b.rect.expand(1.0).contains_rect(rect) && !hidden(*at)).map(|(_, b)| b)
    }

    /// `rect` sits on a head something passes under.
    fn over_passing(&mut self, rect: Rect) -> bool {
        self.heads.iter_mut().rev().find(|h| h.passing && h.band.expand(1.0).contains_rect(rect)).is_some_and(|h| {
            h.shown = true;
            true
        })
    }

    /// The line of light of what the picture in `rect` lies on, where it reaches that one's edge.
    fn line_over(&self, rect: Rect, ppp: f32) -> Option<Shape> {
        let on = self.under(rect)?;
        let (radius, corners, shown) = on.glass?;
        let near = |a: f32, b: f32| (a - b).abs() < 1.5;
        let sides = [near(rect.left(), on.rect.left()), near(rect.right(), on.rect.right()), near(rect.top(), on.rect.top()), near(rect.bottom(), on.rect.bottom())];
        if sides.into_iter().filter(|s| *s).count() < 2 {
            return None;
        }
        let m = glass::material();
        let line = rim(&Rings::new(on.rect, radius, corners, Size::Element), m.rim * SMALLER, m.rim_base, shown, ppp);
        Some(Shape::mesh(within(line, rect.expand(1.0 / ppp))))
    }
}

/// The part of `mesh` in `r`: only the triangles that cross its edge are cut.
fn within(mut mesh: Mesh, r: Rect) -> Mesh {
    let out: Vec<u8> = mesh.vertices.iter().map(|v| u8::from(v.pos.x < r.left()) | u8::from(v.pos.x > r.right()) << 1 | u8::from(v.pos.y < r.top()) << 2 | u8::from(v.pos.y > r.bottom()) << 3).collect();
    let (mut whole, mut across) = (Vec::with_capacity(mesh.indices.len()), Vec::new());
    for t in mesh.indices.chunks_exact(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| out[i as usize]);
        if a & b & c != 0 {
            continue;
        }
        let to = if a | b | c == 0 { &mut whole } else { &mut across };
        to.extend_from_slice(t);
    }
    let cut = if across.is_empty() {
        None
    } else {
        mesh.indices = across;
        Some(paint::clip_mesh_to_convex(&mesh, &[r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()]))
    };
    mesh.indices = whole;
    if mesh.indices.is_empty() {
        return cut.unwrap_or_default();
    }
    if let Some(cut) = cut {
        mesh.append(cut);
    }
    mesh
}

/// No element is smaller than this (a dot, a bar), nor a picture others lie on.
const LEAST: f32 = 17.5;
const LEAST_PICTURE: f32 = 22.0;
/// The radius from which a circle in a colour is a surface.
const LIGHT: f32 = 14.0;

/// Whether something of the shapes `which` is seen in `band`.
fn passes(list: &egui::layers::PaintList, which: std::ops::Range<usize>, band: Rect) -> bool {
    let n = which.len();
    list.all_entries().skip(which.start).take(n).any(|s| {
        !matches!(s.shape, Shape::Noop | Shape::Callback(_)) && crate::blur::overlap(s.clip_rect, band) && crate::blur::overlap(s.shape.visual_bounding_rect().intersect(s.clip_rect), band)
    })
}

/// Gives the elements of every layer their background, when a pass ends ([`looks::install`]'s hook, before anything copies the
/// shapes). Nothing where elements are drawn as ever.
pub(crate) fn elements(ctx: &Context, layers: &[LayerId]) {
    let fill = looks::now().elements;
    if fill == Fill::Transparent {
        return;
    }
    let ground = matches!(fill, Fill::Glass | Fill::Translucent).then(|| behind(ctx)).flatten();
    let drawn = with(ctx, |s| {
        s.on_heads.clear();
        std::mem::take(&mut s.drawn)
    });
    let from = with(ctx, |s| s.ground).filter(|g| g.2 == ctx.cumulative_pass_nr()).map_or(0, |g| g.1 .0 + 1);
    let ppp = ctx.pixels_per_point();
    // (What is set in a place kept for it is noted after what lies on it.)
    let mut drawn = drawn;
    drawn.sort_by_key(|d| d.at);
    // (Which heads something passes under, before anything of it is given another look.)
    let passing: Vec<Rect> = if ground.is_none() {
        Vec::new()
    } else {
        ctx.graphics(|g| {
            let Some(list) = g.get(LayerId::background()) else { return Vec::new() };
            let heads = drawn.iter().filter(|d| d.layer == LayerId::background());
            heads.filter_map(|d| if let What::Head { from } = d.what { passes(list, from..d.at, d.rect).then_some(d.rect) } else { None }).collect()
        })
    };
    let through = Through { heads: if passing.is_empty() { None } else { ground.as_ref().and_then(|g| behind_heads(ctx, g)) }, ground };
    let mut on_heads = Vec::new();
    ctx.graphics_mut(|g| {
        for layer in layers {
            let page = *layer == LayerId::background();
            let mut known = drawn.iter().filter(|d| d.layer == *layer).peekable();
            let mut on = Grounds::default();
            let Some(list) = g.get_mut(*layer) else { continue };
            for i in if page { from } else { 0 }..list.next_idx().0 {
                while known.next_if(|d| d.at < i).is_some() {}
                let known = known.next_if(|d| d.at == i);
                on.at = i;
                list.mutate_shape(ShapeIdx(i), |s| {
                    let clip = s.clip_rect;
                    match known.map(|k| (&k.what, k.rect)) {
                        Some((What::Frame, rect)) => on.push(Base::of(rect, false)),
                        Some((What::Drawing, rect)) => on.push(Base::of(rect, true)),
                        Some((What::Head { from }, band)) => on.heads.push(Head { band, hides: *from..i, passing: page && through.heads.is_some() && passing.contains(&band), shown: false }),
                        Some((What::Filled { radius, color, opacity }, rect)) => {
                            if let Some(new) = element(rect, *radius, looks::corners(), *color, *opacity, fill, &through, page, &mut on, clip, ppp) {
                                s.shape = new;
                            }
                        }
                        None => each(&mut s.shape, fill, &through, page, &mut on, clip, ppp),
                    }
                });
            }
            on_heads.extend(on.heads.iter().filter(|h| h.shown).map(|h| h.band));
        }
    });
    if !on_heads.is_empty() {
        with(ctx, |s| s.on_heads = on_heads);
    }
}

fn each(s: &mut Shape, fill: Fill, behind: &Through, page: bool, on: &mut Grounds, clip: Rect, ppp: f32) {
    match s {
        Shape::Vec(all) => all.iter_mut().for_each(|s| each(s, fill, behind, page, on, clip, ppp)),
        Shape::Rect(r) if r.brush.is_some() => {
            if r.rect.size().min_elem() >= LEAST_PICTURE {
                let line = on.line_over(r.rect.intersect(clip), ppp);
                on.push(Base::of(r.rect, true));
                if let Some(line) = line {
                    *s = Shape::Vec(vec![std::mem::replace(s, Shape::Noop), line]);
                }
            }
        }
        // (A round button, a disc behind a mark.)
        // (A small one in a colour is a light: a status's dot and the ring that goes out from it.)
        Shape::Circle(c) if c.fill.a() > 0 && (c.radius >= LIGHT || !is_tint(c.fill)) => {
            let rect = Rect::from_center_size(c.center, Vec2::splat(c.radius * 2.0));
            if let Some(new) = element(rect, c.radius, Corners::Rounded, c.fill, 1.0, fill, behind, page, on, clip, ppp) {
                let line = (c.stroke.width > 0.0).then(|| Shape::Circle(egui::epaint::CircleShape { fill: Color32::TRANSPARENT, ..*c }));
                *s = match line {
                    Some(line) => Shape::Vec(vec![new, line]),
                    None => new,
                };
            }
        }
        Shape::Rect(r) if r.blur_width <= 0.0 && r.fill.a() > 0 => {
            let c = r.corner_radius;
            let radius = f32::from(c.nw.max(c.ne).max(c.sw).max(c.se));
            if radius < 1.0 {
                if r.fill.a() >= 230 {
                    on.push(Base::of(r.rect, false));
                }
                return;
            }
            // One with a square corner is a part of something (half a button, a tab on its card); a chat bubble has one tighter.
            let whole = (c.nw == c.ne && c.sw == c.se && c.nw == c.sw || c.nw.min(c.ne).min(c.sw).min(c.se) >= 6) && r.angle == 0.0;
            if !whole {
                return;
            }
            // (egui's corners are quarter circles beside our squircles, and a round mark stays round: [`looks::install`]'s.)
            let round = radius >= r.rect.size().min_elem() * 0.5 - 1.0 && (r.rect.width() - r.rect.height()).abs() < 1.0;
            let corners = if round || looks::corners() == Corners::Squircle { Corners::Rounded } else { looks::corners() };
            if let Some(new) = element(r.rect, radius, corners, r.fill, 1.0, fill, behind, page, on, clip, ppp) {
                let line = (r.stroke.width > 0.0).then(|| Shape::Rect(RectShape { fill: Color32::TRANSPARENT, ..r.clone() }));
                *s = match line {
                    Some(line) => Shape::Vec(vec![new, line]),
                    None => new,
                };
            }
        }
        Shape::Mesh(m) if m.texture_id != TextureId::default() => {
            let rect = m.calc_bounds();
            if rect.size().min_elem() >= LEAST_PICTURE {
                let line = on.line_over(rect.intersect(clip), ppp);
                on.push(Base::of(rect, true));
                if let Some(line) = line {
                    *s = Shape::Vec(vec![std::mem::replace(s, Shape::Noop), line]);
                }
            }
        }
        // (A card drawn in colours of its own, a picture's place until it is there: it hides the page as a picture does.)
        Shape::Mesh(m) if m.vertices.first().is_some_and(|v| v.color.a() >= 230) => {
            let rect = m.calc_bounds();
            // (Its first point is its middle, as [`paint::convex_mesh`] has it: a line around something has none.)
            let filled = m.vertices.first().is_some_and(|v| rect.scale_from_center(0.4).contains(v.pos));
            if filled && rect.size().min_elem() >= LEAST_PICTURE {
                on.push(Base::of(rect, true));
            }
        }
        _ => {}
    }
}

/// What is drawn for one surface instead; `None`: it stays as it is.
#[allow(clippy::too_many_arguments)]
fn element(rect: Rect, radius: f32, corners: Corners, color: Color32, opacity: f32, fill: Fill, behind: &Through, page: bool, on: &mut Grounds, clip: Rect, ppp: f32) -> Option<Shape> {
    if rect.size().min_elem() < LEAST || !rect.is_finite() {
        return None;
    }
    let ink = ink(color);
    let under = on.under(rect);
    let (first, picture) = (under.is_none(), under.is_some_and(|b| b.picture));
    if picture {
        return None;
    }
    if ink == Ink::Other {
        // A coloured surface that hides what is behind it is what the rest lies on.
        if color.a() >= 200 {
            on.push(Base::of(rect, false));
        }
        if let Some(b) = behind.ground.filter(|_| first && page && is_tint(color)) {
            let b = if on.over_passing(rect) { behind.heads.unwrap_or(b) } else { b };
            let b = Behind { k: b.k * ground_of(opacity) * (color.a() as f32 / 12.0).min(1.0), ..b };
            on.push(Base { rect, picture: false, glass: (fill == Fill::Glass).then_some((radius, corners, b.k)) });
            if !clip.intersects(rect.expand(2.0)) {
                return Some(Shape::Noop);
            }
            return Some(Shape::Vec(vec![body(rect, radius, corners, fill, &b, Size::Element, true, ppp), flat(rect, radius, corners, tint(color, &glass::material()), ppp)]));
        }
        // (A tint: opaque like the rest where nothing is to shine through the page's.)
        let tinted = fill == Fill::Plain && first && page && color.a() >= 12 && color.a() < 255 && color.to_srgba_unmultiplied()[..3].iter().any(|c| *c > 0x0e);
        if !tinted && first && page && (12..230).contains(&color.a()) {
            left(rect, color);
        }
        return tinted.then(|| flat(rect, radius, corners, opaque(color), ppp));
    }
    // What opens over a page has a surface of its own, which is not the page's background.
    if first && !page {
        if ink == Ink::Step && color.a() >= 180 {
            on.push(Base::of(rect, false));
        }
        return None;
    }
    // How much of it shows by now (a highlight that comes, a page that comes in).
    let shown = ground_of(opacity) * if ink == Ink::White { (color.a() as f32 / 8.0).min(1.0) } else if opacity < 1.0 { 1.0 } else { (color.a() as f32 / 50.0).min(1.0) };
    if first {
        let of_glass = fill == Fill::Glass && behind.ground.is_some();
        on.push(Base { rect, picture: false, glass: of_glass.then(|| (radius, corners, shown * behind.ground.map_or(0.0, |b| b.k))) });
    }
    if !clip.intersects(rect.expand(2.0)) {
        return Some(Shape::Noop);
    }
    // (What shines through is as light as a card already: only what is lighter than one adds to it.)
    let hue = hue(color).filter(|_| ink == Ink::Step);
    let step = step(hue.map_or(color, |(plain, _)| plain));
    let step = if first { (step - CARD).max(0.0) } else { step.min(ON_A_CARD) };
    let lighter = theme::white(step * opacity);
    let lighter = hue.map_or(lighter, |(_, hue)| {
        let [r, g, b, _] = hue.gamma_multiply(opacity).to_array();
        Color32::from_rgba_premultiplied(lighter.r().saturating_add(r), lighter.g().saturating_add(g), lighter.b().saturating_add(b), lighter.a())
    });
    match (fill, first, behind.ground) {
        (Fill::Plain, true, _) => Some(flat(rect, radius, corners, opaque(color).gamma_multiply(shown), ppp)),
        (Fill::Plain, false, _) => (ink == Ink::Step && color.a() < 255).then(|| flat(rect, radius, corners, look::over(color, theme::ink_850()).gamma_multiply(shown), ppp)),
        (_, true, Some(b)) => {
            let b = if on.over_passing(rect) { behind.heads.unwrap_or(b) } else { b };
            let b = Behind { k: b.k * shown, ..b };
            let body = body(rect, radius, corners, fill, &b, Size::Element, true, ppp);
            // (A card has nothing over it: what is not seen is not drawn.)
            Some(if lighter == Color32::TRANSPARENT { body } else { Shape::Vec(vec![body, flat(rect, radius, corners, lighter, ppp)]) })
        }
        // The page cannot shine through here: a surface that looks the same over the page's own dark.
        (_, true, None) => Some(flat(rect, radius, corners, opaque(color).gamma_multiply(shown), ppp)),
        (_, false, _) if ink == Ink::White => None,
        (_, false, _) if lighter == Color32::TRANSPARENT => Some(Shape::Noop),
        (_, false, _) => Some(flat(rect, radius, corners, lighter, ppp)),
    }
}

thread_local! {
    static LEFT: std::cell::RefCell<Option<Vec<(Rect, Color32)>>> = const { std::cell::RefCell::new(None) };
}

/// Notes what lies on the bare page, lets something through and is not one of the surfaces: what a sweep of the pages looks for.
fn left(rect: Rect, color: Color32) {
    LEFT.with(|l| {
        if let Some(l) = l.borrow_mut().as_mut() {
            l.push((rect, color));
        }
    });
}

/// Starts that (pictures alone), and what was noted on this thread since the last call.
pub fn left_as_they_are() -> Vec<(Rect, Color32)> {
    LEFT.with(|l| l.borrow_mut().replace(Vec::new())).unwrap_or_default()
}

fn flat(rect: Rect, radius: f32, corners: Corners, color: Color32, ppp: f32) -> Shape {
    Shape::mesh(paint::convex_mesh(&looks::outline(rect, [radius; 4], corners), |_| color, 0.5 / ppp))
}

/// The brightest that words of a page lie on where its elements are made of what is behind them.
pub fn brightest(looks: &looks::Looks) -> Option<Color32> {
    matches!(looks.elements, Fill::Glass | Fill::Translucent).then(|| glass::material().ground())
}

#[path = "surface_scene.rs"]
mod scene;
pub use scene::Scene;

#[cfg(test)]
#[path = "surface_tests.rs"]
mod tests;
