//! A real blur of everything behind a panel that opens over a page (REQUEST21 3, the chat that grows out of the title
//! bar): the page stays recognisable behind it, blurred and dimmed more the further the panel has opened, and more near
//! the panel than far from it.
//!
//! egui cannot read back what it drew, so (as [`crate::blur`] does under bars) the shapes of the page's layer are drawn
//! a second time offscreen, with the window's own textures, at half the window's density. That copy goes through a
//! dual-filter (Kawase) pyramid: six levels down, each half the size of the one before, then up again from each level,
//! which gives six blurs, each twice as wide as the one before, for a handful of tiny passes. The composite reads, for
//! each pixel, the two blurs around the strength it wants there (the opening's progress, eased towards a floor away from
//! the panel), darkens it, and lays it over the page, which shows through where the wanted blur is almost none.
//!
//! A page that draws the same shapes as last frame is not drawn or blurred again: only the composite runs, with the new
//! strength (a morph over a still page costs one full-window pass a frame). GPU content of its own (a 3D view's paint
//! callback) cannot be drawn again: it is left out of the copy, and the page under it shows through there. What lies behind
//! the window's pages (a moving background) is drawn into the copy from its own picture where that is asked for
//! ([`BackdropCallback::ground`]): what is seen through [`crate::glass`] moves with it.

use crate::tries::Tries;
use crate::blur::{self, atlas_changing, hash_shape, sampler, Fingerprint, Source, Textures, OFFSCREEN};
use crate::meter::Meter;
use egui::emath::TSTransform;
use egui::epaint::textures::TextureOptions;
use egui::epaint::{ClippedPrimitive, Primitive, TextureId};
use egui::layers::ShapeIdx;
use egui::{pos2, Id, LayerId, Painter, Rect, Shape};
use egui_wgpu::wgpu;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::time::Duration;

/// How the page behind looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// How far the panel has opened, 0 (nothing: the page as it is) to 1.
    pub strength: f32,
    /// The strongest blur (a gaussian's sigma, in points), reached next to the panel once it is open.
    pub blur: f32,
    /// How much darker the page gets at full strength next to the panel (0 to 1).
    pub dim: f32,
    /// The panel, in window points, and its corner radius.
    pub focus: Rect,
    pub radius: f32,
    /// Points from the panel's edge over which the strength eases down to [`Look::far`] of itself.
    pub reach: f32,
    /// The share of the strength kept far from the panel (0 to 1).
    pub far: f32,
    /// What lies under the page (the window's own background): the copy is drawn over it, so that what the copy cannot
    /// draw again (the glow, GPU content) does not leave the sharp page showing through the blur.
    pub base: egui::Color32,
}

/// The copy is drawn at this fraction of the window's density: it is about to be blurred.
pub(crate) const DENSITY: f32 = 0.5;

/// Levels of the pyramid under the copy.
const LEVELS: usize = 6;

/// The blur (sigma, in pixels of the copy) of the first level's way up; each level after doubles it.
const SIGMA1: f32 = 1.5;

/// Pixels of the copy's blur under which the page itself shows through, fading the blur in.
const RAMP: f32 = 1.2;

/// Paints, under what `painter` paints next, a blurred and dimmed copy of the shapes `from..` of the layer `source`
/// that reach into `area`. `id` names the GPU objects of this backdrop: keep it stable. Nothing is drawn while the
/// strength is about nothing. False when nothing could be painted (the first frame of a backdrop that falls when the
/// font atlas is being replaced, or the GPU refused what it is drawn with): the caller darkens the page instead, for that frame.
#[allow(clippy::too_many_arguments)]
pub fn behind(painter: &Painter, id: Id, textures: &Textures, source: LayerId, from: ShapeIdx, area: Rect, look: Look) -> bool {
    let ctx = painter.ctx();
    let ppp = ctx.pixels_per_point();
    let snap = |p: egui::Pos2| pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp);
    let area = Rect::from_min_max(snap(area.min), snap(area.max));
    if area.width() < 1.0 || area.height() < 1.0 || look.strength <= 0.002 {
        return true;
    }
    let (size, low) = copied(area, ppp, DENSITY);
    let full = [(area.width() * ppp).round(), (area.height() * ppp).round()];
    let composite = Composite::of(&look, area, ppp, full);
    if !there(textures) || (atlas_changing(ctx, textures) && !is_held(textures, id)) {
        return false;
    }
    let to = ctx.graphics(|g| g.get(source).map_or(0, |l| l.next_idx().0));
    let (painter, at, textures) = (painter.clone(), painter.add(Shape::Noop), textures.clone());
    crate::looks::once_drawn(ctx, move |ctx| {
        // (Without its words for one frame where the font atlas was replaced since.)
        let under = Under { layers: &[(source, from.0..to)], area, low, size, base: look.base, waits: false, stand_ins: &[] };
        let content = under.gather_anyway(ctx, &textures, id);
        let pass = ctx.cumulative_pass_nr();
        painter.set(at, egui_wgpu::Callback::new_paint_callback(area, BackdropCallback { id, content, area, size, composite, pass, now: 0.0, ground: false, every: Duration::ZERO, around: false }));
    });
    true
}

/// Whether there is a copy from before.
fn is_held(textures: &Textures, id: Id) -> bool {
    textures.read().callback_resources.get::<BackdropResources>().and_then(|r| r.backdrops.get(&id)).is_some_and(|b| b.targets.is_some())
}

/// The size of the copy of `area` at `density` (of the window's own), in pixels, and the pixels a point has in it.
pub(crate) fn copied(area: Rect, ppp: f32, density: f32) -> ([u32; 2], f32) {
    let low = ppp * density;
    ([((area.width() * low).ceil() as u32).max(1), ((area.height() * low).ceil() as u32).max(1)], low)
}

/// What a copy is made of.
pub(crate) struct Under<'a> {
    /// The layers, back to front, and which of its shapes.
    pub layers: &'a [(LayerId, Range<usize>)],
    pub area: Rect,
    pub low: f32,
    pub size: [u32; 2],
    pub base: egui::Color32,
    /// A page that changes is taken up at most every [`crate::glass::PAGE_EVERY`] (a dot that pulses in it is no reason to draw
    /// it all again in each frame of what moves over it).
    pub waits: bool,
    /// What is drawn in the copy for a shape that cannot be drawn again (a panel of glass under another one).
    pub stand_ins: &'a [StandIn],
}

/// A shape in the place of another one, in a copy.
#[derive(Clone)]
pub(crate) struct StandIn {
    pub layer: LayerId,
    pub at: usize,
    pub shape: Shape,
}

impl Under<'_> {
    /// Each shape of the layers that shows in the area, where it is in the window.
    fn each(&self, ctx: &egui::Context, mut f: impl FnMut(&egui::epaint::ClippedShape, Rect, TSTransform)) {
        for (layer, which) in self.layers {
            let moved = ctx.layer_transform_to_global(*layer).unwrap_or_default();
            ctx.graphics(|g| {
                let Some(list) = g.get(*layer) else { return };
                for (i, s) in list.all_entries().enumerate().take(which.end).skip(which.start) {
                    let stand_in = self.stand_ins.iter().find(|x| x.at == i && x.layer == *layer).map(|x| egui::epaint::ClippedShape { shape: x.shape.clone(), ..s.clone() });
                    let s = stand_in.as_ref().unwrap_or(s);
                    if matches!(s.shape, Shape::Callback(_) | Shape::Noop) {
                        continue;
                    }
                    let clip = (moved * s.clip_rect).intersect(self.area);
                    if clip.is_positive() && (moved * s.shape.visual_bounding_rect()).intersects(clip) {
                        f(s, clip, moved);
                    }
                }
            });
        }
    }

    /// The copy for this frame: nothing to draw again when the shapes are last frame's (they are not even made into triangles).
    /// `None`: the font atlas is being replaced and there is no copy from before.
    fn gather(&self, ctx: &egui::Context, textures: &Textures, id: Id) -> Option<Content> {
        // Text laid out this frame points into a font atlas the renderer gets only after it: last frame's copy is painted.
        if atlas_changing(ctx, textures) {
            return is_held(textures, id).then_some(Content::Last);
        }
        Some(self.now(ctx, textures, id, true))
    }

    /// [`Under::gather`] for what cannot do without one: the first of all is made without its words where the font atlas is being
    /// replaced (blurred, for one frame).
    pub(crate) fn gather_anyway(&self, ctx: &egui::Context, textures: &Textures, id: Id) -> Content {
        self.gather(ctx, textures, id).unwrap_or_else(|| self.now(ctx, textures, id, false))
    }

    /// Seconds until a page that changed is due, where a copy of this size is held.
    fn wait(&self, ctx: &egui::Context, textures: &Textures, id: Id) -> Option<f64> {
        let renderer = textures.read();
        let b = renderer.callback_resources.get::<BackdropResources>()?.backdrops.get(&id)?;
        (b.shows.is_some() && b.size == self.size && b.targets.is_some()).then(|| b.left(ctx.input(|i| i.time), crate::glass::PAGE_EVERY)).flatten()
    }

    fn now(&self, ctx: &egui::Context, textures: &Textures, id: Id, words: bool) -> Content {
        let mut h = Fingerprint::default();
        (self.size, self.low.to_bits(), self.base.to_array()).hash(&mut h);
        [self.area.min.x, self.area.min.y].map(f32::to_bits).hash(&mut h);
        let (mut known, mut ids) = (true, Vec::new());
        self.each(ctx, |s, clip, moved| {
            [clip.min.x, clip.min.y, clip.max.x, clip.max.y, moved.scaling, moved.translation.x, moved.translation.y].map(f32::to_bits).hash(&mut h);
            (words || !matches!(s.shape, Shape::Text(_))).hash(&mut h);
            known = known && hash_shape(&mut h, &s.shape, &mut ids);
        });
        let quick = h.finish();
        if known {
            let renderer = textures.read();
            let held = renderer.callback_resources.get::<BackdropResources>().and_then(|r| r.backdrops.get(&id));
            // (One of the app's own textures may show something else by now.)
            let same = |b: &Backdrop| {
                b.shows == Some(quick)
                    && b.targets.is_some()
                    && ids.iter().all(|t| match (b.mirrored.get(t), blur::source(&renderer, t)) {
                        (_, Some((Source::Native(_), _))) if !crate::glass::toned_now(&renderer.callback_resources).same(t, b.toned) => false,
                        (Some((mine, _)), Some((now, _))) => *mine == now,
                        (None, None) => true,
                        _ => false,
                    })
            };
            if held.is_some_and(same) {
                return Content::Same;
            }
        }
        if let Some(left) = self.waits.then(|| self.wait(ctx, textures, id)).flatten() {
            ctx.request_repaint_after(Duration::from_secs_f64(left));
            return Content::Last;
        }
        let to_area = TSTransform::from_translation(-self.area.min.to_vec2());
        let mut copies = Vec::new();
        self.each(ctx, |s, clip, moved| {
            if !words && matches!(s.shape, Shape::Text(_)) {
                return;
            }
            let mut copy = s.clone();
            copy.transform(moved);
            copy.clip_rect = clip;
            copy.transform(to_area);
            copies.push(copy);
        });
        let primitives = ctx.tessellate(copies, self.low);
        let mut used: Vec<(TextureId, Source, TextureOptions)> = Vec::new();
        {
            let renderer = textures.read();
            for p in &primitives {
                if let Primitive::Mesh(m) = &p.primitive {
                    if used.iter().any(|(id, _, _)| *id == m.texture_id) {
                        continue;
                    }
                    if let Some((t, o)) = blur::source(&renderer, &m.texture_id) {
                        used.push((m.texture_id, t, o));
                    }
                }
            }
        }
        let fingerprint = if known {
            quick
        } else {
            for p in &primitives {
                let r = p.clip_rect;
                [r.min.x, r.min.y, r.max.x, r.max.y].map(f32::to_bits).hash(&mut h);
                if let Primitive::Mesh(m) = &p.primitive {
                    m.texture_id.hash(&mut h);
                    h.write(bytemuck::cast_slice(&m.indices));
                    h.write(bytemuck::cast_slice(&m.vertices));
                }
            }
            h.finish()
        };
        Content::New(Fresh { primitives, textures: used, ppp: self.low, fingerprint, base: self.base })
    }
}

/// Gives back the GPU objects of the backdrop `id` (its pyramid, its renderer, and its hold on the window's textures the
/// page was drawn with), through the window's renderer. Call it once the backdrop is no longer painted (the panel over
/// it closed): nothing else would, as only a painted backdrop's next frame looks after them. True when it held any.
pub fn release(textures: &Textures, id: Id) -> bool {
    let mut renderer = textures.write();
    let Some(res) = renderer.callback_resources.get_mut::<BackdropResources>() else { return false };
    match res.backdrops.remove(&id) {
        Some(backdrop) => {
            res.give_back(backdrop);
            true
        }
        None => false,
    }
}

/// What the backdrop `id` holds now: the window's textures it keeps a hold on, and its pyramid's size (`None`: nothing).
pub fn held(textures: &Textures, id: Id) -> Option<(usize, [u32; 2])> {
    let renderer = textures.read();
    let res = renderer.callback_resources.get::<BackdropResources>()?;
    res.backdrops.get(&id).map(|b| (b.mirrored.len(), b.size))
}

/// Gives back what every backdrop holds (the window minimized or put away); one still painted makes its own again at its next
/// frame. How many held any.
pub fn shed_all(resources: &mut egui_wgpu::CallbackResources) -> usize {
    let Some(res) = resources.get_mut::<BackdropResources>() else { return 0 };
    let all: Vec<Backdrop> = res.backdrops.drain().map(|(_, b)| b).collect();
    let n = all.len();
    all.into_iter().for_each(|b| res.give_back(b));
    n
}

/// How many backdrops hold GPU objects now.
pub fn count(textures: &Textures) -> usize {
    textures.read().callback_resources.get::<BackdropResources>().map_or(0, |r| r.backdrops.len())
}

/// The composite's uniforms (see the shader's `C`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Composite {
    /// Area in window pixels (w, h); the strongest blur in pixels of the copy; strength.
    size: [f32; 4],
    /// The panel in area pixels: centre, half size.
    focus: [f32; 4],
    /// Its corner radius and the reach (window pixels), the far share, the dim.
    shape: [f32; 4],
    /// Linear target (set at prepare), the copy's density, the ramp, unused.
    extra: [f32; 4],
    /// Where something opaque lies over it and it is not painted: the corners, in area pixels (nowhere when empty).
    hole: [f32; 4],
}

impl Composite {
    pub(crate) fn of(look: &Look, area: Rect, ppp: f32, full: [f32; 2]) -> Self {
        let focus = look.focus.translate(-area.min.to_vec2());
        Self {
            size: [full[0], full[1], look.blur * ppp * DENSITY, look.strength.clamp(0.0, 1.0)],
            focus: [focus.center().x * ppp, focus.center().y * ppp, focus.width() * 0.5 * ppp, focus.height() * 0.5 * ppp],
            shape: [look.radius * ppp, look.reach.max(1.0) * ppp, look.far.clamp(0.0, 1.0), look.dim.clamp(0.0, 1.0)],
            extra: [0.0, DENSITY, RAMP, 0.0],
            hole: [0.0; 4],
        }
    }

    /// Left out where something opaque lies over it (corners in area pixels).
    pub(crate) fn around(self, hole: [f32; 4]) -> Self {
        Self { hole, ..self }
    }
}

/// The page's copy for this frame.
pub(crate) enum Content {
    /// Last frame's is painted (the font atlas is being replaced, or a change waits its turn).
    Last,
    /// The shapes are last frame's.
    Same,
    New(Fresh),
}

pub(crate) struct Fresh {
    /// Tessellated in area coordinates at the copy's density.
    primitives: Vec<ClippedPrimitive>,
    textures: Vec<(TextureId, Source, TextureOptions)>,
    ppp: f32,
    fingerprint: u64,
    base: egui::Color32,
}

pub(crate) struct BackdropCallback {
    pub id: Id,
    pub content: Content,
    pub area: Rect,
    /// The copy's size in pixels.
    pub size: [u32; 2],
    pub composite: Composite,
    pub pass: u64,
    /// The interface's time, where `ground` asks for it.
    pub now: f64,
    /// What lies behind the window's pages is drawn in the copy too, from its own picture ([`crate::background::again`]).
    pub ground: bool,
    /// How often what moves by itself in that is taken up at most.
    pub every: Duration,
    /// Painted around [`Composite::around`]'s hole.
    pub around: bool,
}

pub(crate) const SHADER: &str = r#"
// A pass reads `size.xy` as one texel of its source (1 / width, 1 / height); the composite reads all of it.
struct C {
    size: vec4<f32>,
    focus: vec4<f32>,
    shape: vec4<f32>,
    extra: vec4<f32>,
    hole: vec4<f32>,
};
@group(0) @binding(0) var<uniform> c: C;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var src: texture_2d<f32>;
@group(0) @binding(3) var b1: texture_2d<f32>;
@group(0) @binding(4) var b2: texture_2d<f32>;
@group(0) @binding(5) var b3: texture_2d<f32>;
@group(0) @binding(6) var b4: texture_2d<f32>;
@group(0) @binding(7) var b5: texture_2d<f32>;
@group(0) @binding(8) var b6: texture_2d<f32>;

struct V {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> V {
    let q = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: V;
    o.pos = vec4<f32>(q.x * 2.0 - 1.0, 1.0 - q.y * 2.0, 0.0, 1.0);
    o.uv = q;
    return o;
}

// A strip around the hole, its corners in turn, each outside then inside, back to the first; without a hole, all of it.
@vertex
fn vs_around(@builtin(vertex_index) i: u32) -> V {
    let k = (i / 2u) % 4u;
    var q = vec2<f32>(f32(k == 1u || k == 2u), f32(k >= 2u));
    if (c.hole.z <= c.hole.x) {
        let j = min(i, 3u);
        q = vec2<f32>(f32(j & 1u), f32(j >> 1u));
    } else if (i % 2u == 1u) {
        q = mix(c.hole.xy, c.hole.zw, q) / c.size.xy;
    }
    var o: V;
    o.pos = vec4<f32>(q.x * 2.0 - 1.0, 1.0 - q.y * 2.0, 0.0, 1.0);
    o.uv = q;
    return o;
}

fn tap(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(src, samp, uv, 0.0);
}

// Dual filter, down: the centre four times and four corners half a texel of the source away.
fn down_at(uv: vec2<f32>) -> vec4<f32> {
    let h = c.size.xy * 0.5;
    var sum = tap(uv) * 4.0;
    sum += tap(uv - h);
    sum += tap(uv + h);
    sum += tap(uv + vec2<f32>(h.x, -h.y));
    sum += tap(uv - vec2<f32>(h.x, -h.y));
    return sum / 8.0;
}

// Dual filter, up: a tent of eight taps around the pixel, the source's texel apart.
fn up_at(uv: vec2<f32>) -> vec4<f32> {
    let h = c.size.xy * 0.5;
    var sum = tap(uv + vec2<f32>(-h.x * 2.0, 0.0));
    sum += tap(uv + vec2<f32>(-h.x, h.y)) * 2.0;
    sum += tap(uv + vec2<f32>(0.0, h.y * 2.0));
    sum += tap(uv + vec2<f32>(h.x, h.y)) * 2.0;
    sum += tap(uv + vec2<f32>(h.x * 2.0, 0.0));
    sum += tap(uv + vec2<f32>(h.x, -h.y)) * 2.0;
    sum += tap(uv + vec2<f32>(0.0, -h.y * 2.0));
    sum += tap(uv + vec2<f32>(-h.x, -h.y)) * 2.0;
    return sum / 12.0;
}

fn srgb_to_linear(x: vec3<f32>) -> vec3<f32> {
    let lo = x / 12.92;
    let hi = pow((x + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, x <= vec3<f32>(0.04045));
}

fn rounded_rect(q: vec2<f32>, centre: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let d = abs(q - centre) - half + vec2<f32>(r);
    return length(max(d, vec2<f32>(0.0))) + min(max(d.x, d.y), 0.0) - r;
}

fn level(k: i32, uv: vec2<f32>) -> vec4<f32> {
    switch k {
        case 0: { return textureSampleLevel(src, samp, uv, 0.0); }
        case 1: { return textureSampleLevel(b1, samp, uv, 0.0); }
        case 2: { return textureSampleLevel(b2, samp, uv, 0.0); }
        case 3: { return textureSampleLevel(b3, samp, uv, 0.0); }
        case 4: { return textureSampleLevel(b4, samp, uv, 0.0); }
        case 5: { return textureSampleLevel(b5, samp, uv, 0.0); }
        default: { return textureSampleLevel(b6, samp, uv, 0.0); }
    }
}

// The page at `uv` with a blur of `sigma` pixels of the copy: level k (from 1) blurs SIGMA1 * 2^(k-1).
fn blurred(uv: vec2<f32>, sigma: f32) -> vec4<f32> {
    let k = log2(max(sigma, 1e-4) / SIGMA1) + 1.0;
    if (k <= 1.0) {
        return mix(level(0, uv), level(1, uv), clamp(sigma / SIGMA1, 0.0, 1.0));
    }
    if (k >= 6.0) {
        return level(6, uv);
    }
    let lo = i32(floor(k));
    return mix(level(lo, uv), level(lo + 1, uv), k - f32(lo));
}

// The copy over the page (premultiplied): as blurred as the pixel wants (strongest next to the panel), darker, and
// fading out where the blur wanted is about none.
fn strength_at(uv: vec2<f32>) -> f32 {
    let d = rounded_rect(uv * c.size.xy, c.focus.xy, c.focus.zw, c.shape.x);
    let near = 1.0 - smoothstep(0.0, c.shape.y, max(d, 0.0));
    return c.size.w * mix(c.shape.z, 1.0, near);
}

@fragment
fn fs_composite(in: V) -> @location(0) vec4<f32> {
    let s = strength_at(in.uv);
    let sigma = s * c.size.z;
    let col = blurred(in.uv, sigma);
    let a = clamp(sigma / c.extra.z, 0.0, 1.0);
    // What the copy lacks (the window's glow and other GPU content of its own) stays the page's, darkened all the same:
    // over the page, the blurred copy at `a`, then everything darker by `dim`.
    let dim = c.shape.w * s;
    var rgb = col.rgb;
    if (c.extra.x > 0.5 && col.a > 0.0) {
        rgb = srgb_to_linear(col.rgb / col.a) * col.a;
    }
    let keep = (1.0 - a * col.a) * (1.0 - dim);
    return vec4<f32>(rgb * a * (1.0 - dim), 1.0 - keep);
}

// The same in the place of the page, where the desktop is behind it and the copy as clear as the page: how much of the page goes,
// and what is there instead.
@fragment
fn fs_composite_away(in: V) -> @location(0) vec4<f32> {
    let s = strength_at(in.uv);
    let a = clamp(s * c.size.z / c.extra.z, 0.0, 1.0);
    return vec4<f32>(0.0, 0.0, 0.0, 1.0 - (1.0 - a) * (1.0 - c.shape.w * s));
}
@fragment
fn fs_composite_add(in: V) -> @location(0) vec4<f32> {
    let s = strength_at(in.uv);
    let sigma = s * c.size.z;
    let col = blurred(in.uv, sigma);
    let a = clamp(sigma / c.extra.z, 0.0, 1.0);
    let dim = c.shape.w * s;
    var rgb = col.rgb;
    if (c.extra.x > 0.5 && col.a > 0.0) {
        rgb = srgb_to_linear(col.rgb / col.a) * col.a;
    }
    return vec4<f32>(rgb * a * (1.0 - dim), col.a * a * (1.0 - dim) + dim);
}
"#;

/// The pyramid drawn, a pass for each level.
const DRAWN: &str = r#"
@fragment
fn fs_down(in: V) -> @location(0) vec4<f32> { return down_at(in.uv); }
@fragment
fn fs_up(in: V) -> @location(0) vec4<f32> { return up_at(in.uv); }
"#;

/// The pyramid dispatched: the same colours, written at each texel's middle.
const DISPATCHED: &str = r#"
@group(1) @binding(0) var into: texture_storage_2d<rgba8unorm, write>;

fn middle(id: vec2<u32>) -> vec2<f32> {
    return (vec2<f32>(id) + 0.5) / vec2<f32>(textureDimensions(into));
}
@compute @workgroup_size(8, 8)
fn cs_down(@builtin(global_invocation_id) id: vec3<u32>) {
    if (all(id.xy < textureDimensions(into))) { textureStore(into, id.xy, down_at(middle(id.xy))); }
}
@compute @workgroup_size(8, 8)
fn cs_up(@builtin(global_invocation_id) id: vec3<u32>) {
    if (all(id.xy < textureDimensions(into))) { textureStore(into, id.xy, up_at(middle(id.xy))); }
}
"#;

/// The shader, with the first level's blur written in and the `steps` the GPU takes.
pub(crate) fn shader(steps: &str) -> String {
    SHADER.replace("SIGMA1", &format!("{SIGMA1:.4}")) + steps
}

/// How the pyramid is made: all in one compute pass (what that saves is told at [`crate::blur`]), or each level drawn in a
/// pass of its own where there is no compute.
enum Steps {
    Dispatched { down: wgpu::ComputePipeline, up: wgpu::ComputePipeline, into: wgpu::BindGroupLayout },
    Drawn { down: wgpu::RenderPipeline, up: wgpu::RenderPipeline },
}

/// GPU objects of the backdrops, kept in egui-wgpu's callback resources.
pub struct BackdropResources {
    steps: Steps,
    composite: wgpu::RenderPipeline,
    /// That in the place of the page ([`crate::glass`]' `Through`), in a window the desktop may be seen through.
    through: Option<[wgpu::RenderPipeline; 2]>,
    pass_layout: wgpu::BindGroupLayout,
    pub(crate) composite_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pub(crate) linear_target: bool,
    pub(crate) backdrops: HashMap<Id, Backdrop>,
    /// What making the copies costs this GPU.
    pub(crate) meter: Meter,
    /// One that was given back, holding nothing of a page: its renderer's pipeline takes the next opening's first frame otherwise (as [`crate::blur`] keeps a band).
    spare: Option<Backdrop>,
    /// How many renderers were made (what the spare is for).
    made: u32,
    /// How many copies were drawn and blurred (tests, the bench).
    pub(crate) copies: u64,
}

/// One backdrop's renderer (for the copy), its textures and passes.
pub(crate) struct Backdrop {
    renderer: egui_wgpu::Renderer,
    /// The window renderer's textures as this renderer knows them.
    mirrored: HashMap<TextureId, (Source, TextureId)>,
    size: [u32; 2],
    targets: Option<Targets>,
    composite_uniforms: wgpu::Buffer,
    shows: Option<u64>,
    pass: u64,
    /// The triangles its renderer holds, to draw them again over another picture of the background; and what they lie on.
    kept: Vec<ClippedPrimitive>,
    kept_ppp: f32,
    base: egui::Color32,
    /// The background's picture in the copy ([`crate::background::Again`]), and when the copy was drawn (the interface's time).
    ground: u64,
    drawn_at: Option<f64>,
    /// Which one of [`crate::surface`]'s pictures the copy was drawn with, and which of all copies it is.
    toned: u64,
    pub(crate) made: u64,
    /// The glass painted from it.
    pub(crate) glass: Option<crate::glass::Drawn>,
}

impl Backdrop {
    /// The copy as it was drawn, not blurred.
    pub(crate) fn content(&self) -> Option<&wgpu::Texture> {
        self.targets.as_ref().map(|t| t.content.texture())
    }

    /// What the composite reads (and the glass).
    pub(crate) fn reads(&self) -> Option<&wgpu::BindGroup> {
        self.targets.as_ref().map(|t| &t.composite)
    }

    /// Seconds until `every` has passed since the copy was drawn (`None`: it has; so it is when time was set back).
    fn left(&self, now: f64, every: Duration) -> Option<f64> {
        let since = now - self.drawn_at?;
        (0.0..every.as_secs_f64()).contains(&since).then(|| every.as_secs_f64() - since)
    }
}

/// The ways up: from level k (1 to 6) to level max(k - 2, 0), the last one being blur k.
fn chain(k: usize) -> std::ops::RangeInclusive<usize> {
    k.saturating_sub(2)..=k - 1
}

struct Targets {
    content: wgpu::TextureView,
    /// In the order they run (the downs, then each way up).
    passes: Vec<Step>,
    composite: wgpu::BindGroup,
}

/// One level made from another.
struct Step {
    target: wgpu::TextureView,
    size: [u32; 2],
    from: wgpu::BindGroup,
    /// The target as what a dispatch writes ([`Steps::Dispatched`]).
    into: Option<wgpu::BindGroup>,
    down: bool,
}

/// A backdrop not painted for this many passes gives its textures back.
const FORGET_AFTER: u64 = 120;

/// Creates the pipelines for render targets of `format` (call once per renderer).
pub fn install(device: &wgpu::Device, format: wgpu::TextureFormat, msaa_samples: u32, resources: &mut egui_wgpu::CallbackResources) {
    install_as(device, format, msaa_samples, resources, blur::dispatches(&device.limits()));
}

pub(crate) fn install_as(device: &wgpu::Device, format: wgpu::TextureFormat, msaa_samples: u32, resources: &mut egui_wgpu::CallbackResources, dispatched: bool) {
    crate::tries::put(device, resources, WHAT, move |device| made(device, format, msaa_samples, dispatched));
}

const WHAT: &str = "backdrop"; // i18n: not shown (the log)

/// Whether a page can be copied and blurred: the pipelines are there, and a renderer for the next copy is not being waited for.
pub(crate) fn there(textures: &Textures) -> bool {
    let renderer = textures.read();
    renderer.callback_resources.get::<BackdropResources>().is_some() && !renderer.callback_resources.get::<Tries>().is_some_and(|t| t.waits(WHAT))
}

fn made(device: &wgpu::Device, format: wgpu::TextureFormat, msaa_samples: u32, dispatched: bool) -> BackdropResources {
    let visibility = if dispatched { wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE } else { wgpu::ShaderStages::FRAGMENT };
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("orbiters backdrop"), source: crate::tries::text(shader(if dispatched { DISPATCHED } else { DRAWN })) }); // i18n: not shown (names a graphics debugger shows)
    let texture = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    let common = [
        wgpu::BindGroupLayoutEntry {
            binding: 0,
            // (The page around a panel of glass is drawn as a strip: its corners are in there.)
            visibility: visibility | wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
        texture(2),
    ];
    let pass_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("orbiters backdrop pass"), entries: &common }); // i18n: not shown (names a graphics debugger shows)
    let mut entries = common.to_vec();
    entries.extend((0..LEVELS as u32).map(|i| texture(3 + i)));
    let composite_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("orbiters backdrop composite"), entries: &entries }); // i18n: not shown (names a graphics debugger shows)
    let pipeline = |layout: &wgpu::BindGroupLayout, entry: &str, format: wgpu::TextureFormat, blend: Option<wgpu::BlendState>, samples: u32| {
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("orbiters backdrop"), // i18n: not shown (names a graphics debugger shows)
            bind_group_layouts: &[Some(layout)],
            immediate_size: 0,
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("orbiters backdrop"), // i18n: not shown (names a graphics debugger shows)
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), buffers: &[], compilation_options: Default::default() },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(entry),
                targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        })
    };
    let steps = if dispatched {
        let into = blur::into_layout(device);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("orbiters backdrop"), // i18n: not shown (names a graphics debugger shows)
            bind_group_layouts: &[Some(&pass_layout), Some(&into)],
            immediate_size: 0,
        });
        let step = |entry: &str| blur::step(device, &pipeline_layout, &module, entry);
        Steps::Dispatched { down: step("cs_down"), up: step("cs_up"), into }
    } else {
        Steps::Drawn { down: pipeline(&pass_layout, "fs_down", OFFSCREEN, None, 1), up: pipeline(&pass_layout, "fs_up", OFFSCREEN, None, 1) }
    };
    let over = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
    let composite = pipeline(&composite_layout, "fs_composite", format, over, msaa_samples.max(1));
    let through = crate::see_through::can_be().then(|| {
        let [away, add] = crate::glass::in_its_place();
        [pipeline(&composite_layout, "fs_composite_away", format, Some(away), msaa_samples.max(1)), pipeline(&composite_layout, "fs_composite_add", format, Some(add), msaa_samples.max(1))]
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("orbiters backdrop"), // i18n: not shown (names a graphics debugger shows)
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    BackdropResources {
        steps,
        composite,
        through,
        pass_layout,
        composite_layout,
        sampler,
        linear_target: format.is_srgb(),
        backdrops: HashMap::new(),
        meter: Meter::new(device),
        spare: None,
        made: 0,
        copies: 0,
    }
}

impl BackdropResources {
    /// A backdrop no longer painted: what it holds of the page goes, its renderer stays for the next one.
    fn give_back(&mut self, mut backdrop: Backdrop) {
        backdrop.release();
        self.spare.get_or_insert(backdrop);
    }

    /// The backdrop `id`, or the spare.
    fn take(&mut self, id: Id) -> Option<Backdrop> {
        self.backdrops.remove(&id).or_else(|| self.spare.take())
    }
}

/// A new backdrop's renderer. None where it is refused (it compiles a pipeline of its own): what lies over the page is plain until there is one.
fn renderer(device: &wgpu::Device, resources: &mut egui_wgpu::CallbackResources) -> Option<Backdrop> {
    if Tries::of(resources).waits(WHAT) {
        return None;
    }
    let device = device.clone();
    Tries::first(resources, WHAT, move || {
        let backdrop = crate::tries::make(&device, || Backdrop::new(&device))?;
        Ok(Box::new(move |r: &mut egui_wgpu::CallbackResources| {
            if let Some(res) = r.get_mut::<BackdropResources>() {
                res.made += 1;
                res.spare = Some(backdrop);
            }
        }))
    });
    resources.get_mut::<BackdropResources>()?.spare.take()
}

impl Backdrop {
    fn new(device: &wgpu::Device) -> Self {
        let renderer = egui_wgpu::Renderer::new(device, OFFSCREEN, egui_wgpu::RendererOptions { msaa_samples: 1, dithering: true, ..Default::default() });
        let composite_uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("orbiters backdrop composite"), // i18n: not shown (names a graphics debugger shows)
            size: std::mem::size_of::<Composite>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { renderer, mirrored: HashMap::new(), size: [0, 0], targets: None, composite_uniforms, shows: None, pass: 0, kept: Vec::new(), kept_ppp: 1.0, base: egui::Color32::BLACK, ground: 0, drawn_at: None, toned: 0, made: 0, glass: None }
    }

    /// Knows exactly this frame's textures; true when that changed anything.
    fn mirror(&mut self, device: &wgpu::Device, textures: &[(TextureId, Source, TextureOptions)]) -> bool {
        let stale: Vec<TextureId> =
            self.mirrored.iter().filter(|(id, (t, _))| !textures.iter().any(|(i, u, _)| i == *id && u == t)).map(|(id, _)| *id).collect();
        let mut changed = !stale.is_empty();
        for id in stale {
            if let Some((_, mine)) = self.mirrored.remove(&id) {
                self.renderer.free_texture(&mine);
            }
        }
        for (id, texture, options) in textures {
            if self.mirrored.contains_key(id) {
                continue;
            }
            let view = texture.view();
            let mine = self.renderer.register_native_texture_with_sampler_options(device, &view, sampler(*options));
            self.mirrored.insert(*id, (texture.clone(), mine));
            changed = true;
        }
        changed
    }

    fn release(&mut self) {
        for (_, (_, mine)) in self.mirrored.drain() {
            self.renderer.free_texture(&mine);
        }
        self.targets = None;
        self.shows = None;
        self.size = [0, 0];
        self.kept = Vec::new();
        (self.ground, self.drawn_at, self.glass) = (0, None, None);
    }

    fn resize(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, res: &BackdropResources, size: [u32; 2]) {
        if self.size == size && self.targets.is_some() {
            return;
        }
        self.size = size;
        self.shows = None;
        let mut sizes = vec![size];
        for _ in 0..LEVELS {
            let [w, h] = *sizes.last().unwrap_or(&size);
            sizes.push([w.div_ceil(2).max(1), h.div_ceil(2).max(1)]);
        }
        let made = match &res.steps {
            Steps::Dispatched { .. } => wgpu::TextureUsages::STORAGE_BINDING,
            Steps::Drawn { .. } => wgpu::TextureUsages::RENDER_ATTACHMENT,
        };
        let view = |[w, h]: [u32; 2], made: wgpu::TextureUsages| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("orbiters backdrop"), // i18n: not shown (names a graphics debugger shows)
                    size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: OFFSCREEN,
                    usage: made | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let uniforms = |texel_of: [u32; 2]| {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("orbiters backdrop pass"), // i18n: not shown (names a graphics debugger shows)
                size: std::mem::size_of::<Composite>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let mut texel = [0.0f32; std::mem::size_of::<Composite>() / 4];
            texel[..2].copy_from_slice(&[1.0 / texel_of[0] as f32, 1.0 / texel_of[1] as f32]);
            queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&texel));
            buffer
        };
        let group = |layout: &wgpu::BindGroupLayout, uniforms: &wgpu::Buffer, textures: &[&wgpu::TextureView]| {
            let mut entries = vec![
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&res.sampler) },
            ];
            entries.extend(
                textures.iter().enumerate().map(|(i, t)| wgpu::BindGroupEntry { binding: 2 + i as u32, resource: wgpu::BindingResource::TextureView(t) }),
            );
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("orbiters backdrop"), layout, entries: &entries }) // i18n: not shown (names a graphics debugger shows)
        };
        let step = |target: &wgpu::TextureView, size: [u32; 2], from: wgpu::BindGroup, down: bool| {
            let into = match &res.steps {
                Steps::Dispatched { into, .. } => Some(blur::into_group(device, into, target)),
                Steps::Drawn { .. } => None,
            };
            Step { target: target.clone(), size, from, into, down }
        };
        // (Read back by [`crate::surroundings`].)
        let content = view(size, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        // Down: level i from level i - 1 (level 0 is the copy).
        let downs: Vec<wgpu::TextureView> = (1..=LEVELS).map(|i| view(sizes[i], made)).collect();
        let mut passes = Vec::new();
        for i in 1..=LEVELS {
            let source = if i == 1 { &content } else { &downs[i - 2] };
            let bind = group(&res.pass_layout, &uniforms(sizes[i - 1]), &[source]);
            passes.push(step(&downs[i - 1], sizes[i], bind, true));
        }
        // Up from each level, to two levels above it (the first two to the copy's own size).
        let mut blurs = Vec::new();
        for k in 1..=LEVELS {
            let mut from = downs[k - 1].clone();
            let mut from_size = sizes[k];
            for level in chain(k).rev() {
                let target = view(sizes[level], made);
                let bind = group(&res.pass_layout, &uniforms(from_size), &[&from]);
                passes.push(step(&target, sizes[level], bind, false));
                from = target;
                from_size = sizes[level];
            }
            blurs.push(from);
        }
        let mut inputs: Vec<&wgpu::TextureView> = vec![&content];
        inputs.extend(blurs.iter());
        let composite = group(&res.composite_layout, &self.composite_uniforms, &inputs);
        self.targets = Some(Targets { content, passes, composite });
    }
}

/// Lets go of the textures of backdrops no longer painted.
fn forget_old(res: &mut BackdropResources, pass: u64) {
    let old: Vec<Id> = res.backdrops.iter().filter(|(_, b)| b.pass + FORGET_AFTER < pass).map(|(id, _)| *id).collect();
    for id in old {
        if let Some(backdrop) = res.backdrops.remove(&id) {
            res.give_back(backdrop);
        }
    }
}

pub(crate) fn begin(encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, clear: wgpu::Color, timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>) -> wgpu::RenderPass<'static> {
    encoder
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("orbiters backdrop"), // i18n: not shown (names a graphics debugger shows)
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes,
            multiview_mask: None,
        })
        .forget_lifetime()
}

/// A pass over what `view` holds already.
pub(crate) fn begin_over(encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) -> wgpu::RenderPass<'static> {
    encoder
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("orbiters backdrop"), // i18n: not shown (names a graphics debugger shows)
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }, depth_slice: None })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
            multiview_mask: None,
        })
        .forget_lifetime()
}

impl Backdrop {
    /// Draws the triangles it holds over the background's picture, and blurs that.
    fn redraw(&mut self, encoder: &mut wgpu::CommandEncoder, steps: &Steps, meter: &mut Meter, ground: &[crate::background::Again]) {
        let Some(t) = &self.targets else { return };
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: self.size, pixels_per_point: self.kept_ppp };
        // The offscreen texture holds gamma-encoded colours, as egui's own do.
        let [r, g, b, a] = self.base.to_normalized_gamma_f32().map(f64::from);
        let timed = meter.start((self.size[0] * self.size[1]) as f32);
        {
            let mut pass = begin(encoder, &t.content, wgpu::Color { r, g, b, a }, if timed { meter.drawn(0, true, true) } else { None });
            for g in ground {
                g.draw(&mut pass);
            }
            self.renderer.render(&mut pass, &self.kept, &screen);
        }
        match steps {
            Steps::Dispatched { down, up, .. } => {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("orbiters backdrop"), timestamp_writes: if timed { meter.dispatched(1) } else { None } }); // i18n: not shown (names a graphics debugger shows)
                for s in &t.passes {
                    pass.set_pipeline(if s.down { down } else { up });
                    pass.set_bind_group(0, &s.from, &[]);
                    pass.set_bind_group(1, &s.into, &[]);
                    pass.dispatch_workgroups(s.size[0].div_ceil(8), s.size[1].div_ceil(8), 1);
                }
            }
            Steps::Drawn { down, up } => {
                let last = t.passes.len() - 1;
                for (i, s) in t.passes.iter().enumerate() {
                    let marks = if timed && (i == 0 || i == last) { meter.drawn(1, i == 0, i == last) } else { None };
                    let mut pass = begin(encoder, &s.target, wgpu::Color::TRANSPARENT, marks);
                    pass.set_pipeline(if s.down { down } else { up });
                    pass.set_bind_group(0, &s.from, &[]);
                    pass.draw(0..3, 0..1);
                }
            }
        }
        if timed {
            meter.end(self.pass);
        }
    }
}

impl egui_wgpu::CallbackTrait for BackdropCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        // (Painted before this one, the background's picture is this frame's by now.)
        let stamp = if self.ground { crate::background::stamp(resources, self.area, self.pass) } else { 0 };
        let toned = crate::glass::toned_now(resources);
        let Some(res) = resources.get_mut::<BackdropResources>() else { return Vec::new() };
        res.meter.read(device, queue, self.pass);
        forget_old(res, self.pass);
        let linear_target = res.linear_target;
        let Some(mut backdrop) = res.take(self.id).or_else(|| renderer(device, resources)) else { return Vec::new() };
        backdrop.pass = self.pass;
        let composite = Composite { extra: [if linear_target { 1.0 } else { 0.0 }, self.composite.extra[1], self.composite.extra[2], 0.0], ..self.composite };
        queue.write_buffer(&backdrop.composite_uniforms, 0, bytemuck::bytes_of(&composite));
        let mut commands = Vec::new();
        let mut redraw = false;
        if let Content::New(content) = &self.content {
            // An area wider than a texture can be is drawn at a lower density instead of failing validation.
            let limit = device.limits().max_texture_dimension_2d.max(1) as f32;
            let k = (limit / self.size[0].max(1) as f32).min(limit / self.size[1].max(1) as f32).min(1.0);
            let size = self.size.map(|v| ((v as f32 * k).floor() as u32).max(1));
            let textures_changed = backdrop.mirror(device, &content.textures);
            if let Some(res) = resources.get::<BackdropResources>() {
                backdrop.resize(device, queue, res, size);
            }
            let redrawn = content.textures.iter().any(|(id, t, _)| matches!(t, Source::Native(_)) && !toned.same(id, backdrop.toned));
            // (Pictures the app draws itself are told by nothing to have changed: seen through glass, they move as often as it does.)
            let due = !self.ground || backdrop.left(self.now, self.every).is_none();
            if textures_changed || (redrawn && due) || backdrop.shows != Some(content.fingerprint) {
                let mirrored = &backdrop.mirrored;
                backdrop.kept = content
                    .primitives
                    .iter()
                    .filter_map(|p| match &p.primitive {
                        Primitive::Mesh(m) => mirrored.get(&m.texture_id).map(|(_, mine)| {
                            let mut m = m.clone();
                            m.texture_id = *mine;
                            ClippedPrimitive { clip_rect: p.clip_rect, primitive: Primitive::Mesh(m) }
                        }),
                        Primitive::Callback(_) => None,
                    })
                    .collect();
                (backdrop.kept_ppp, backdrop.base) = (content.ppp * k, content.base);
                let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: backdrop.kept_ppp };
                commands = backdrop.renderer.update_buffers(device, queue, encoder, &backdrop.kept, &screen);
                backdrop.shows = Some(content.fingerprint);
                redraw = true;
            }
        }
        if !redraw && self.ground && stamp != backdrop.ground && backdrop.shows.is_some() {
            redraw = backdrop.left(self.now, self.every).is_none();
        }
        if redraw {
            let ground = if self.ground { crate::glass::ground(device, queue, resources, self.area, self.pass) } else { Vec::new() };
            let Some(res) = resources.get_mut::<BackdropResources>() else { return commands };
            res.copies += 1;
            (backdrop.ground, backdrop.drawn_at, backdrop.toned, backdrop.made) = (stamp, Some(self.now), toned.version, res.copies);
            backdrop.redraw(encoder, &res.steps, &mut res.meter, &ground);
        }
        if let Some(res) = resources.get_mut::<BackdropResources>() {
            res.backdrops.insert(self.id, backdrop);
        }
        commands
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let Some(res) = resources.get::<BackdropResources>() else { return };
        let Some(reads) = res.backdrops.get(&self.id).and_then(Backdrop::reads) else { return };
        let through = crate::see_through::now().is_some();
        let around = if self.around { crate::glass::around(resources, through) } else { None };
        let vertices = if around.is_some() { 0..10 } else { 0..3 };
        let whole = || res.through.as_ref().filter(|_| through).map_or(vec![&res.composite], |two| two.iter().collect());
        pass.set_bind_group(0, reads, &[]);
        for pipeline in around.unwrap_or_else(whole) {
            pass.set_pipeline(pipeline);
            pass.draw(vertices.clone(), 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shader_parses_with_its_constants_written_in() {
        for steps in [DISPATCHED, DRAWN] {
            let module = naga::front::wgsl::parse_str(&shader(steps)).expect("the backdrop's shader parses");
            let mut validator = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty());
            validator.validate(&module).expect("the backdrop's shader is valid");
        }
    }

    /// Dispatched in one pass or drawn level by level (a GPU without compute), what is behind a panel is the same picture.
    #[test]
    fn what_is_behind_a_panel_is_the_same_dispatched_or_drawn() {
        for adapter in crate::offscreen::Offscreen::every_window_gpu() {
            let name = adapter.get_info().name;
            let one = |dispatched: bool| {
                let mut gpu = crate::offscreen::Offscreen::on(adapter.clone()).expect("a device");
                gpu.blur_as(dispatched);
                let ctx = egui::Context::default();
                crate::install(&ctx);
                let textures = gpu.textures().clone();
                let mut picture = None;
                for _ in 0..3 {
                    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(637.0, 411.0))), ..Default::default() };
                    picture = gpu
                        .frame(
                            &ctx,
                            input,
                            |ui| {
                                for i in 0..40u8 {
                                    let at = pos2(f32::from(i) * 16.0, f32::from(i % 7) * 57.0);
                                    ui.painter().rect_filled(Rect::from_min_size(at, egui::vec2(23.0, 61.0)), 0.0, egui::Color32::from_rgb(i * 6, 255 - i * 5, 90 + i * 4));
                                }
                                let area = ui.max_rect();
                                let look = Look { strength: 1.0, blur: 24.0, dim: 0.3, focus: area.shrink(140.0), radius: 20.0, reach: 200.0, far: 0.1, base: egui::Color32::BLACK };
                                behind(ui.painter(), Id::unique("backdrop-same-test"), &textures, ui.layer_id(), ShapeIdx(0), area, look);
                            },
                            true,
                        )
                        .expect("a frame");
                }
                picture.expect("its picture")
            };
            let (dispatched, drawn) = (one(true), one(false));
            let worst = dispatched.pixels.iter().zip(&drawn.pixels).flat_map(|(a, b)| (0..4).map(|c| a.to_array()[c].abs_diff(b.to_array()[c]))).max().unwrap();
            let shades: std::collections::HashSet<_> = drawn.pixels.iter().collect();
            eprintln!("{name}: by {worst} of 255 at most, {} shades", shades.len());
            assert!(shades.len() > 1000, "something blurred shows");
            assert!(worst <= 2, "{name}: {worst}");
        }
    }

    /// Verify-r21 major 9: a backdrop holds its pyramid and the window's textures the page was drawn with (a picture of
    /// the page here) only while it is painted: released, nothing is held; after a resize while open, one set at the new
    /// size; over repeated open/close cycles, nothing accumulates. On the offscreen GPU (skipped without one).
    #[test]
    fn a_backdrop_holds_nothing_once_released_after_a_resize_and_over_cycles() {
        let Ok(mut gpu) = crate::offscreen::Offscreen::new() else {
            eprintln!("no GPU adapter: skipped");
            return;
        };
        let ctx = egui::Context::default();
        crate::install(&ctx);
        let textures = gpu.textures().clone();
        let id = Id::unique("backdrop-release-test");
        let picture = ctx.load_texture("page-picture", egui::ColorImage::filled([8, 8], egui::Color32::RED), Default::default());
        let mut frame = |size: egui::Vec2, open: bool| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
            gpu.frame_timed(&ctx, input, |ui| {
                let page = Rect::from_min_size(pos2(10.0, 10.0), egui::vec2(120.0, 80.0));
                ui.painter().image(picture.id(), page, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
                ui.painter().text(pos2(20.0, 120.0), egui::Align2::LEFT_TOP, "page text", egui::FontId::proportional(14.0), egui::Color32::WHITE);
                if open {
                    let area = ui.max_rect();
                    let look = Look { strength: 1.0, blur: 12.0, dim: 0.3, focus: area.shrink(40.0), radius: 20.0, reach: 200.0, far: 0.5, base: egui::Color32::BLACK };
                    behind(ui.painter(), id, &textures, ui.layer_id(), ShapeIdx(0), area, look);
                }
            })
            .expect("a frame");
        };
        let small = egui::vec2(320.0, 240.0);
        let timed = |frame: &mut dyn FnMut(egui::Vec2, bool), open: bool| {
            let began = std::time::Instant::now();
            frame(small, open);
            began.elapsed().as_secs_f64() * 1000.0
        };
        frame(small, false);
        frame(small, false);
        let first = timed(&mut frame, true);
        for _ in 0..2 {
            frame(small, true);
        }
        let still = timed(&mut frame, true);
        let (mirrored, size) = held(&textures, id).expect("held while painted");
        assert!(mirrored >= 2, "the font atlas and the page's picture: {mirrored}");
        assert!(size[0] > 0 && size[1] > 0);
        // Closed: nothing paints it any more, and nothing else would give its objects back.
        frame(small, false);
        assert!(held(&textures, id).is_some(), "still held after the last painted frame (the leak this release fixes)");
        assert!(release(&textures, id));
        assert_eq!((held(&textures, id), count(&textures)), (None, 0));
        assert!(!release(&textures, id), "nothing left to give back");
        // A resize while open: one pyramid, at the new size.
        frame(small, true);
        frame(egui::vec2(480.0, 300.0), true);
        let (_, resized) = held(&textures, id).expect("held");
        assert!(resized[0] > size[0], "{resized:?} after {size:?}");
        assert_eq!(count(&textures), 1);
        assert!(release(&textures, id));
        // Repeated cycles.
        let mut again = Vec::new();
        for _ in 0..5 {
            again.push(timed(&mut frame, true));
            frame(small, true);
            assert_eq!(count(&textures), 1);
            frame(small, false);
            assert!(release(&textures, id));
            assert_eq!(count(&textures), 0);
        }
        // VRR-28: each opening made a renderer, its shaders and pipeline compiled on the first frame.
        println!("the first frame of an opening: {first:.2} ms made anew, {again:.2?} ms from the spare; a frame of an open one {still:.2} ms");
        let renderer = textures.read();
        let resources = renderer.callback_resources.get::<BackdropResources>().unwrap();
        assert_eq!(resources.made, 1, "one renderer for every opening");
        let spare = resources.spare.as_ref().expect("kept for the next");
        assert!(spare.mirrored.is_empty() && spare.targets.is_none(), "and it holds nothing of a page");
    }

    #[test]
    fn the_composite_is_told_the_panel_in_pixels_of_the_area() {
        let look = Look { strength: 2.0, blur: 24.0, dim: 0.4, focus: Rect::from_min_size(pos2(300.0, 40.0), egui::vec2(600.0, 500.0)), radius: 20.0, reach: 300.0, far: 0.5, base: egui::Color32::BLACK };
        let area = Rect::from_min_size(pos2(0.0, 40.0), egui::vec2(1280.0, 780.0));
        let c = Composite::of(&look, area, 2.0, [2560.0, 1560.0]);
        assert_eq!(c.size, [2560.0, 1560.0, 24.0, 1.0], "strength clamped, blur in pixels of the half-density copy");
        assert_eq!(c.focus, [1200.0, 500.0, 600.0, 500.0]);
        assert_eq!(c.shape, [40.0, 600.0, 0.5, 0.4]);
    }
}
