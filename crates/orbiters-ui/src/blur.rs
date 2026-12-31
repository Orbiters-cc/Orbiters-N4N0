//! Progressive blur where scrolled content passes under a bar (the title bar, a page's heading): the one behind the
//! Orbiters website's navigation bar, layer for layer. The website stacks seven `backdrop-filter: blur()` layers with a
//! gradient mask each, then a black gradient ([`LAYERS`], [`TINT`]: `frontend/src/components/navbar/progressive-blur.css`
//! in the server repository); a band taller than its bar keeps the strongest blur above the ramp, as the website does over
//! a phone's safe area. Change both together.
//!
//! egui cannot read back what it drew, so the shapes reaching into the band are drawn a second time offscreen, with the
//! window's own textures, then blurred and painted in place of the sharp ones. The wide blurs run on small copies (an
//! eighth and a sixteenth of the size), each layer reading what the ones before it left, as in a browser. A band whose
//! content and size are what they were last frame is not blurred again: its last result is painted, one texture read a
//! pixel.
//!
//! The blurs run as the dispatches of one compute pass ([`Steps::Dispatched`]), drawn pass by pass only on a GPU without
//! compute. wgpu records each pass in two command lists of its own, and NVIDIA's Direct3D 12 driver keeps ~0.22 MB for
//! every list that was ever in flight at once, for as long as the window lives: thirteen passes a frame, two or three
//! frames in flight, were 15 MB from the first scroll on.

use crate::tries::Tries;
use egui::epaint::emath::TSTransform;
use egui::epaint::textures::{TextureFilter, TextureOptions, TextureWrapMode};
use egui::epaint::{ClippedPrimitive, Primitive, TextureId};
use egui::layers::ShapeIdx;
use egui::{pos2, Id, Rect, Shape, Ui};
use egui_wgpu::wgpu;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// One of the website's blur layers.
pub struct Layer {
    /// `blur()`'s radius: the gaussian's standard deviation (points).
    pub sigma: f32,
    /// Its mask, in points from the top of the bar ([`BAR`] tall): clear at the top and opaque from `start` (`fades_in`) or
    /// opaque from the top down to `start`, then fading out to nothing at `end` (never, when infinite).
    pub fades_in: bool,
    pub start: f32,
    pub end: f32,
    pub opacity: f32,
}

/// The website's bar (points): what the layers' masks are measured in.
pub const BAR: f32 = 80.0;

/// `.blur1` to `.blur7` of the website's `progressive-blur.css`.
pub const LAYERS: [Layer; 7] = [
    Layer { sigma: 32.0, fades_in: false, start: 24.0, end: 56.0, opacity: 1.0 },
    Layer { sigma: 16.0, fades_in: true, start: 12.0, end: 40.0, opacity: 1.0 },
    Layer { sigma: 8.0, fades_in: true, start: 24.0, end: 48.0, opacity: 1.0 },
    Layer { sigma: 4.0, fades_in: true, start: 38.4, end: 64.0, opacity: 1.0 },
    Layer { sigma: 2.0, fades_in: true, start: 48.0, end: 76.0, opacity: 1.0 },
    Layer { sigma: 1.0, fades_in: true, start: 64.0, end: 80.0, opacity: 1.0 },
    Layer { sigma: 1.0, fades_in: true, start: 16.0, end: f32::INFINITY, opacity: 0.5 },
];

/// `.blur-gradient`: this much black down to this many points from the bar's top, then fading out at its bottom.
pub const TINT: (f32, f32) = (0.32, 12.0);

/// How much of a layer shows `y` points under the top of the website's bar.
pub fn mask(layer: &Layer, y: f32) -> f32 {
    let fade_in = if layer.fades_in { (y / layer.start).clamp(0.0, 1.0) } else { 1.0 };
    let fade_out = if layer.end.is_finite() { ((layer.end - y) / (layer.end - layer.start)).clamp(0.0, 1.0) } else { 1.0 };
    layer.opacity * fade_in.min(fade_out)
}

/// The renderer that holds the textures the shapes use: the window's, or an offscreen one.
pub type Textures = Arc<egui::mutex::RwLock<egui_wgpu::Renderer>>;

/// What a texture of the window's renderer is made of, for a renderer of our own to draw it too.
#[derive(Clone, PartialEq)]
pub(crate) enum Source {
    /// egui's: another picture is another texture.
    Egui(wgpu::Texture),
    /// The app's own (a 3D view): drawn into again without a word.
    Native(wgpu::TextureView),
}

impl Source {
    pub(crate) fn view(&self) -> wgpu::TextureView {
        match self {
            Self::Egui(t) => t.create_view(&wgpu::TextureViewDescriptor::default()),
            Self::Native(v) => v.clone(),
        }
    }
}

/// The texture `id` of `renderer`.
pub(crate) fn source(renderer: &egui_wgpu::Renderer, id: &TextureId) -> Option<(Source, TextureOptions)> {
    let t = renderer.texture(id)?;
    match (&t.texture, t.options, &t.native) {
        (Some(texture), Some(o), _) => Some((Source::Egui(texture.clone()), o)),
        (_, _, Some((view, o))) => Some((Source::Native(view.clone()), *o)),
        _ => None,
    }
}

/// The index the next shape of `ui`'s layer gets: where the content to blur starts.
pub fn next_shape(ui: &Ui) -> ShapeIdx {
    ui.ctx().graphics_mut(|g| g.entry(ui.layer_id()).next_idx())
}

/// A column of [`tint`]: where it is, where its band ends, and how much of the tint shows there (1 all of it).
#[derive(Clone, Copy, Debug)]
pub struct Tinted {
    pub x: f32,
    pub bottom: f32,
    pub strength: f32,
}

/// The website's black gradient over the bands, from `top` down, there whether anything passes under or not. Between two
/// columns it goes from the one's to the other's, so that bands of different heights side by side show no edge.
pub fn tint(ui: &Ui, top: f32, columns: &[Tinted]) {
    use egui::epaint::{Mesh, Vertex, WHITE_UV};
    if crate::is_plain() || columns.len() < 2 {
        return;
    }
    // (Straight between these rows in every column.)
    let mut rows: Vec<f32> = columns.iter().flat_map(|c| [c.bottom - BAR + TINT.1, c.bottom]).filter(|y| *y > top).chain([top]).collect();
    rows.sort_by(f32::total_cmp);
    rows.dedup();
    let mut mesh = Mesh::default();
    for y in &rows {
        for c in columns {
            let a = TINT.0 * c.strength * ((c.bottom - y) / (BAR - TINT.1)).clamp(0.0, 1.0);
            mesh.vertices.push(Vertex { pos: pos2(c.x, *y), uv: WHITE_UV, color: crate::theme::black(a) });
        }
    }
    let n = columns.len() as u32;
    for (row, col) in (0..rows.len() as u32 - 1).flat_map(|r| (0..n - 1).map(move |c| (r, c))) {
        let i = row * n + col;
        mesh.indices.extend([i, i + 1, i + n, i + n, i + 1, i + n + 1]);
    }
    let (left, right) = (columns[0].x, columns[columns.len() - 1].x);
    beyond(ui, Rect::from_x_y_ranges(left..=right, top..=top)).add(Shape::mesh(mesh));
}

/// Takes the shapes `from..` of `ui`'s layer out of `band` (their clip ends at its bottom edge) and paints what they
/// drew there as the website's navigation bar shows what passes under it, without its darkening ([`tint`]). The bar's ramp ([`BAR`] points) ends at the
/// band's bottom edge. Call it after the content and before what sits on the band (the bar's text and buttons). `id` names
/// the band's GPU objects: keep it stable, and give each band drawn in a frame its own (two sharing one would blur with
/// each other's targets).
pub fn under(ui: &Ui, id: Id, textures: &Textures, from: ShapeIdx, band: Rect) {
    let ctx = ui.ctx();
    let ppp = ctx.pixels_per_point();
    // On whole pixels, so the copy rasterizes exactly as the sharp content it continues.
    let snap = |p: egui::Pos2| pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp);
    let band = Rect::from_min_max(snap(band.min), snap(band.max));
    if band.width() < 1.0 || band.height() < 1.0 {
        return;
    }
    if crate::is_plain() || !there(textures) {
        // Optimized mode (and the retro theme, where nothing is blurred): skip offscreen GPU render + multi-pass Gaussian blur pyramid completely.
        // Clip scrolled content cleanly at the header bottom and draw a lightweight translucent header bar.
        ctx.graphics_mut(|g| {
            let list = g.entry(ui.layer_id());
            for i in from.0..list.next_idx().0 {
                list.mutate_shape(ShapeIdx(i), |s| {
                    if overlap(s.clip_rect, band) {
                        s.clip_rect.min.y = s.clip_rect.min.y.max(band.max.y);
                    }
                });
            }
        });
        crate::surface::head(ui.painter(), band, from);
        ui.painter().rect_filled(band, 0.0, crate::theme::alpha(crate::theme::ink_950(), 0.9));
        // Release any cached GPU blur band for this id when switching from Normal/Best look to Optimized.
        let has_band = textures
            .read()
            .callback_resources
            .get::<BlurResources>()
            .is_some_and(|r| r.bands.contains_key(&id));
        if has_band {
            if let Some(res) = textures.write().callback_resources.get_mut::<BlurResources>() {
                res.bands.remove(&id);
            }
        }
        return;
    }
    let size = [(band.width() * ppp).round() as u32, (band.height() * ppp).round() as u32];
    let painter = beyond(ui, band);
    let (layer, at, textures) = (ui.layer_id(), crate::surface::head(&painter, band, from), textures.clone());
    crate::looks::once_drawn(ctx, move |ctx| {
        if atlas_changing(ctx, &textures) {
            // Text laid out this frame points into a font atlas the renderer gets only after this frame: blurred with
            // the one it has, it would come out garbled. The content stays sharp for this one frame.
            return;
        }
        if let Some(mut callback) = blurred(ctx, layer, id, &textures, from..at, band, size, ppp) {
            callback.heads = crate::surface::on_head(ctx, band);
            painter.set(at, egui_wgpu::Callback::new_paint_callback(band, callback));
        }
    });
}

/// Whether some of `a` is in `b`. Two that only touch do not ([`Rect::intersects`] says they do): a band beside another one
/// would cut that one off at its own end.
pub(crate) fn overlap(a: Rect, b: Rect) -> bool {
    a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
}

/// The copy of what passes under `band` (the shapes `which`), blurred, to be painted in its place.
#[allow(clippy::too_many_arguments)]
fn blurred(ctx: &egui::Context, layer_id: egui::LayerId, id: Id, textures: &Textures, which: std::ops::Range<ShapeIdx>, band: Rect, size: [u32; 2], ppp: f32) -> Option<BlurCallback> {
    let pass = ctx.cumulative_pass_nr();
    // (Its buffers are kept from frame to frame.)
    thread_local! {
        static SCRATCH: std::cell::RefCell<(Vec<(ShapeIdx, Rect)>, Vec<TextureId>)> = const { std::cell::RefCell::new((Vec::new(), Vec::new())) };
    }
    let to_band = TSTransform::from_translation(-band.min.to_vec2());
    let mut shape_h = Fingerprint::default();
    (size, ppp.to_bits(), [band.min.x, band.min.y].map(f32::to_bits)).hash(&mut shape_h);
    let mut shape_hashable = true;

    SCRATCH.with(|cell| {
        let (hits, tex_ids) = &mut *cell.borrow_mut();
        hits.clear();
        tex_ids.clear();

        ctx.graphics_mut(|g| {
            let list = g.entry(layer_id);
            for i in which.start.0..which.end.0.min(list.next_idx().0) {
                let idx = ShapeIdx(i);
                list.mutate_shape(idx, |s| {
                    if !overlap(s.clip_rect, band) {
                        return;
                    }
                    if !overlap(s.shape.visual_bounding_rect().intersect(s.clip_rect), band) {
                        return;
                    }
                    // GPU content of its own (a 3D view) is not drawn again: it ends at the band.
                    if !matches!(s.shape, Shape::Callback(_)) {
                        let clipped = s.clip_rect.intersect(band);
                        hits.push((idx, clipped));
                        if shape_hashable {
                            [clipped.min.x, clipped.min.y, clipped.max.x, clipped.max.y].map(f32::to_bits).hash(&mut shape_h);
                            if !hash_shape(&mut shape_h, &s.shape, tex_ids) {
                                shape_hashable = false;
                            }
                        }
                    }
                    s.clip_rect.min.y = s.clip_rect.min.y.max(band.max.y);
                });
            }
        });
        if hits.is_empty() {
            return None;
        }

        if shape_hashable {
            let shape_fp = shape_h.finish();
            let renderer = textures.read();
            let cache_hit = renderer
                .callback_resources
                .get::<BlurResources>()
                .and_then(|res| res.bands.get(&id))
                .is_some_and(|b| {
                    b.shows_shape == Some(shape_fp)
                        && b.requested_size == size
                        && b.targets.is_some()
                        && tex_ids.iter().all(|tid| match (b.mirrored.get(tid), source(&renderer, tid)) {
                            // (One of the app's own may show something else by now. The surfaces' picture is made anew only when this frame
                            // is drawn: whether it was is seen then, [`Band::redraw`].)
                            (_, Some((Source::Native(_), _))) if !crate::glass::toned_now(&renderer.callback_resources).holds(tid) => false,
                            (Some((mirrored, _)), Some((cur, _))) => *mirrored == cur,
                            (None, None) => true,
                            _ => false,
                        })
                });
            drop(renderer);
            if cache_hit {
                return Some(BlurCallback {
                    id,
                    primitives: egui::mutex::Mutex::new(Vec::new()),
                    textures: Vec::new(),
                    size,
                    ppp,
                    fingerprint: shape_fp,
                    shape_fingerprint: Some(shape_fp),
                    cached: true,
                    pass,
                    heads: None,
                });
            }
        }

        let mut copies = Vec::with_capacity(hits.len());
        ctx.graphics_mut(|g| {
            let list = g.entry(layer_id);
            for &(idx, clipped) in hits.iter() {
                list.mutate_shape(idx, |s| {
                    let mut copy = s.clone();
                    copy.clip_rect = clipped;
                    copy.transform(to_band);
                    copies.push(copy);
                });
            }
        });
        let primitives = ctx.tessellate(copies, ppp);
        let mut used: Vec<(TextureId, Source, TextureOptions)> = Vec::new();
        {
            let renderer = textures.read();
            for p in &primitives {
                if let Primitive::Mesh(m) = &p.primitive {
                    if used.iter().any(|(id, _, _)| *id == m.texture_id) {
                        continue;
                    }
                    if let Some((t, o)) = source(&renderer, &m.texture_id) {
                        used.push((m.texture_id, t, o));
                    }
                }
            }
        }
        let shape_fp = shape_hashable.then(|| shape_h.finish());
        let fingerprint = match shape_fp {
            Some(fp) => fp,
            None => {
                let mut h = Fingerprint::default();
                (size, ppp.to_bits()).hash(&mut h);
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
            }
        };
        Some(BlurCallback {
            id,
            primitives: egui::mutex::Mutex::new(primitives),
            textures: used,
            size,
            ppp,
            fingerprint,
            shape_fingerprint: shape_fp,
            cached: false,
            pass,
            heads: None,
        })
    })
}

/// `ui`'s painter, also over what `band` reaches of the left of it.
fn beyond(ui: &Ui, band: Rect) -> egui::Painter {
    let clip = ui.clip_rect();
    let mut painter = ui.painter().clone();
    // (`with_clip_rect` only ever makes it smaller.)
    painter.set_clip_rect(clip.with_min_x(clip.left().min(band.left())));
    painter
}

fn push_tex_id(tex_ids: &mut Vec<TextureId>, tid: TextureId) {
    if !tex_ids.contains(&tid) {
        tex_ids.push(tid);
    }
}

/// Fast pre-tessellation shape fingerprint: hashes all geometry/visual fields of common egui shapes
/// without cloning or tessellating them. Returns `false` if an exotic shape (e.g. closure-colored UV
/// stroke or bezier) requires falling back to tessellated mesh fingerprinting.
pub(crate) fn hash_shape(h: &mut Fingerprint, shape: &Shape, tex_ids: &mut Vec<TextureId>) -> bool {
    match shape {
        Shape::Noop | Shape::Callback(_) => {
            0u8.hash(h);
            true
        }
        Shape::Vec(list) => {
            1u8.hash(h);
            list.len().hash(h);
            for s in list {
                if !hash_shape(h, s, tex_ids) {
                    return false;
                }
            }
            true
        }
        Shape::Rect(r) => {
            2u8.hash(h);
            [r.rect.min.x, r.rect.min.y, r.rect.max.x, r.rect.max.y, r.stroke.width, r.blur_width]
                .map(f32::to_bits)
                .hash(h);
            let tid = r.fill_texture_id();
            (r.corner_radius, r.fill, r.stroke.color, r.stroke_kind as u8, tid, r.round_to_pixels).hash(h);
            if let Some(brush) = &r.brush {
                [brush.uv.min.x, brush.uv.min.y, brush.uv.max.x, brush.uv.max.y].map(f32::to_bits).hash(h);
            }
            if tid != TextureId::default() || r.fill != egui::Color32::TRANSPARENT {
                push_tex_id(tex_ids, tid);
            }
            true
        }
        Shape::Circle(c) => {
            3u8.hash(h);
            [c.center.x, c.center.y, c.radius, c.stroke.width].map(f32::to_bits).hash(h);
            (c.fill, c.stroke.color).hash(h);
            push_tex_id(tex_ids, TextureId::default());
            true
        }
        Shape::LineSegment { points, stroke } => {
            4u8.hash(h);
            [points[0].x, points[0].y, points[1].x, points[1].y, stroke.width].map(f32::to_bits).hash(h);
            stroke.color.hash(h);
            push_tex_id(tex_ids, TextureId::default());
            true
        }
        Shape::Text(t) => {
            5u8.hash(h);
            [t.pos.x, t.pos.y, t.angle, t.opacity_factor, t.galley.pixels_per_point, t.galley.rect.min.x, t.galley.rect.min.y, t.galley.rect.max.x, t.galley.rect.max.y]
                .map(f32::to_bits)
                .hash(h);
            (t.override_text_color, t.fallback_color, t.underline.width.to_bits(), t.underline.color, t.galley.job.sections.len()).hash(h);
            h.write(t.galley.job.text.as_bytes());
            for sec in &t.galley.job.sections {
                (sec.byte_range.start, sec.byte_range.end, sec.format.color, sec.format.font_id.size.to_bits()).hash(h);
            }
            push_tex_id(tex_ids, TextureId::default());
            true
        }
        Shape::Mesh(m) => {
            6u8.hash(h);
            m.texture_id.hash(h);
            (m.indices.len(), m.vertices.len()).hash(h);
            h.write(bytemuck::cast_slice(&m.indices));
            h.write(bytemuck::cast_slice(&m.vertices));
            push_tex_id(tex_ids, m.texture_id);
            true
        }
        Shape::Path(p) => {
            let egui::epaint::ColorMode::Solid(stroke_color) = p.stroke.color else {
                return false;
            };
            7u8.hash(h);
            (p.closed, p.fill, p.stroke.width.to_bits(), stroke_color, p.stroke.kind as u8, p.points.len()).hash(h);
            for pt in &p.points {
                [pt.x, pt.y].map(f32::to_bits).hash(h);
            }
            push_tex_id(tex_ids, TextureId::default());
            true
        }
        Shape::Ellipse(e) => {
            8u8.hash(h);
            [e.center.x, e.center.y, e.radius.x, e.radius.y, e.stroke.width].map(f32::to_bits).hash(h);
            (e.fill, e.stroke.color).hash(h);
            push_tex_id(tex_ids, TextureId::default());
            true
        }
        _ => false,
    }
}

/// Whether the font atlas is being replaced this frame (it grew, or egui cleared it once full): the renderer's copy
/// is then not the one this frame's text was laid out in.
pub(crate) fn atlas_changing(ctx: &egui::Context, textures: &Textures) -> bool {
    #[derive(Clone, Copy)]
    struct Seen {
        pass: u64,
        fill: f32,
        cleared: bool,
    }
    let (size, fill) = ctx.fonts(|f| (f.font_image_size(), f.font_atlas_fill_ratio()));
    let uploaded = textures.read().texture(&TextureId::default()).and_then(|t| t.texture.as_ref().map(|t| [t.width() as usize, t.height() as usize]));
    let pass = ctx.cumulative_pass_nr();
    // Once per frame, for every band of it: a clear shows as the atlas filling less than it did.
    let cleared = ctx.data_mut(|d| {
        let seen = d.get_temp_mut_or_insert_with(Id::unique("orbiters-blur-atlas"), || Seen { pass, fill, cleared: false });
        if seen.pass != pass {
            *seen = Seen { pass, fill, cleared: fill < seen.fill };
        }
        seen.cleared
    });
    uploaded != Some(size) || cleared
}

/// What a band shows, summed up (a fast multiplicative hash of the copies' meshes and the band's size and look):
/// the same as last frame, last frame's blur is painted again.
#[derive(Default)]
pub(crate) struct Fingerprint(u64);

impl Fingerprint {
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

impl Hasher for Fingerprint {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for w in words {
            self.add(u64::from_le_bytes(*w));
        }
        if !rest.is_empty() {
            let mut last = [0u8; 8];
            last[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(last) ^ ((rest.len() as u64) << 56));
        }
    }

    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }
}

const SHADER: &str = r#"
struct U {
    // Band width and height (pixels), the bar's top edge and the pixels a point has.
    band: vec4<f32>,
    // This pass: the step between texels along the blur (uv), the layer it blurs for (0: only what `t0` holds), how many
    // pairs of taps; in the last pass, 1 when the window stores linear colour.
    pass_: vec4<f32>,
    // Pairs of taps: how far (texels) and how heavy; the middle tap's weight in the first one's z.
    taps: array<vec4<f32>, PAIRS>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var t0: texture_2d<f32>;
@group(0) @binding(3) var t1: texture_2d<f32>;
@group(0) @binding(4) var t2: texture_2d<f32>;
@group(0) @binding(5) var t3: texture_2d<f32>;
@group(0) @binding(6) var t4: texture_2d<f32>;
@group(0) @binding(7) var t5: texture_2d<f32>;
@group(0) @binding(8) var t6: texture_2d<f32>;

struct V {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// One triangle over the viewport, uv 0 to 1 from its top left corner.
@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> V {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: V;
    o.pos = vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
    o.uv = p;
    return o;
}

// Half the size: each texel the mean of four.
fn half_at(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t0, samp, uv, 0.0);
}

// How much of layer `i` shows on this row (blur::mask).
fn mask(i: u32, y: f32) -> f32 {
    var layers = array<vec4<f32>, 7>(LAYERS);
    let l = layers[i];
    let fade_in = select(1.0, clamp(y / l.y, 0.0, 1.0), l.x > 0.5);
    let fade_out = clamp((l.z - y) / (l.z - l.y), 0.0, 1.0);
    return l.w * min(fade_in, fade_out);
}

// What the content, and each wide blur, still counts for after the first `n` layers: (content, first, second, third).
fn left(n: u32, y: f32) -> vec4<f32> {
    var w = vec4<f32>(1.0, 0.0, 0.0, 0.0);
    if (n > 0u) { let m = mask(0u, y); w = vec4<f32>(1.0 - m, m, 0.0, 0.0); }
    if (n > 1u) { let m = mask(1u, y); w = vec4<f32>(w.xy * (1.0 - m), m, 0.0); }
    if (n > 2u) { let m = mask(2u, y); w = vec4<f32>(w.xyz * (1.0 - m), m); }
    return w;
}

fn row(uv: vec2<f32>) -> f32 {
    return (uv.y * u.band.y - u.band.z) / u.band.w;
}

fn under(uv: vec2<f32>, w: vec4<f32>, n: u32) -> vec4<f32> {
    var c = textureSampleLevel(t0, samp, uv, 0.0) * w.x;
    if (n > 0u) { c += textureSampleLevel(t1, samp, uv, 0.0) * w.y; }
    if (n > 1u) { c += textureSampleLevel(t2, samp, uv, 0.0) * w.z; }
    if (n > 2u) { c += textureSampleLevel(t3, samp, uv, 0.0) * w.w; }
    return c;
}

// One direction of a gaussian, of what the layers before left (their masks only change from row to row, so the blur along
// a row may mix them itself).
fn blur_at(uv: vec2<f32>) -> vec4<f32> {
    let n = u32(u.pass_.z);
    let w = left(n, row(uv));
    var sum = under(uv, w, n) * u.taps[0].z;
    for (var i = 0u; i < u32(u.pass_.w); i++) {
        let d = u.pass_.xy * u.taps[i].x;
        sum += (under(uv + d, w, n) + under(uv - d, w, n)) * u.taps[i].y;
    }
    return sum;
}

// A small blur in one go: nine bilinear taps, a gaussian of `sigma` texels.
fn small(t: texture_2d<f32>, uv: vec2<f32>, sigma: f32) -> vec4<f32> {
    let g = exp(vec2<f32>(-0.5, -2.0) / (sigma * sigma));
    let side = g.x + g.y;
    let d = (g.x + 2.0 * g.y) / side / vec2<f32>(textureDimensions(t));
    let k = side / (1.0 + 2.0 * side);
    let m = 1.0 - 2.0 * k;
    return textureSampleLevel(t, samp, uv, 0.0) * m * m
        + (textureSampleLevel(t, samp, uv + vec2<f32>(d.x, 0.0), 0.0) + textureSampleLevel(t, samp, uv - vec2<f32>(d.x, 0.0), 0.0)
            + textureSampleLevel(t, samp, uv + vec2<f32>(0.0, d.y), 0.0) + textureSampleLevel(t, samp, uv - vec2<f32>(0.0, d.y), 0.0)) * m * k
        + (textureSampleLevel(t, samp, uv + d, 0.0) + textureSampleLevel(t, samp, uv - d, 0.0)
            + textureSampleLevel(t, samp, uv + vec2<f32>(d.x, -d.y), 0.0) + textureSampleLevel(t, samp, uv + vec2<f32>(-d.x, d.y), 0.0)) * k * k;
}

// Every layer together. The last four are small enough next to how slowly their masks change that they are taken as one
// blur whose variance is the sum of those showing, between pictures of deviation 0, 1, 2 and 4.6 points.
fn all_at(uv: vec2<f32>) -> vec4<f32> {
    let y = row(uv);
    if (y <= 0.0) {
        return textureSampleLevel(t1, samp, uv, 0.0);
    }
    let w = left(3u, y);
    let wide = textureSampleLevel(t1, samp, uv, 0.0) * w.y + textureSampleLevel(t2, samp, uv, 0.0) * w.z + textureSampleLevel(t3, samp, uv, 0.0) * w.w;
    let a = mask(3u, y);
    let b = mask(4u, y);
    let p = mask(5u, y);
    let q = mask(6u, y);
    let n = (p + q) * 0.0583;
    let of_a = min(0.699 + 0.233 * b + n, 1.0);
    let not_ab = (1.0 - a) * (1.0 - b);
    let w4 = a * of_a + (1.0 - a) * b * n;
    let w2 = a * (1.0 - of_a) + (1.0 - a) * b * (1.0 - n) + not_ab * p * q / 3.0;
    let w1 = not_ab * (p + q - 2.0 * p * q + p * q * 2.0 / 3.0);
    let w0 = not_ab * (1.0 - p) * (1.0 - q);
    // On a dense screen the two small blurs come from smaller copies.
    let scale = u.band.w;
    var c = textureSampleLevel(t0, samp, uv, 0.0) * w0;
    if (scale < 1.75) {
        c += small(t0, uv, scale) * w1 + small(t5, uv, scale) * w2;
    } else {
        c += small(t5, uv, scale * 0.5) * w1 + small(t6, uv, scale * 0.5) * w2;
    }
    return wide * (w0 + w1 + w2) + c * w.x + textureSampleLevel(t4, samp, uv, 0.0) * w4;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

// The blurred band over the window (premultiplied).
@fragment
fn fs_paint(in: V) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(t0, samp, in.uv, 0.0);
    if (u.pass_.w > 0.5 && c.a > 0.0) {
        return vec4<f32>(srgb_to_linear(c.rgb / c.a) * c.a, c.a);
    }
    return c;
}
"#;

/// The steps drawn, one pass each.
const DRAWN: &str = r#"
@fragment
fn fs_half(in: V) -> @location(0) vec4<f32> { return half_at(in.uv); }
@fragment
fn fs_blur(in: V) -> @location(0) vec4<f32> { return blur_at(in.uv); }
@fragment
fn fs_all(in: V) -> @location(0) vec4<f32> { return all_at(in.uv); }
"#;

/// The steps dispatched: the same colours, written at the texel's middle as a triangle over the whole target would. The rows
/// above `u.taps[0].w` are not read: they are left clear.
const DISPATCHED: &str = r#"
@group(1) @binding(0) var into: texture_storage_2d<rgba8unorm, write>;

fn middle(id: vec2<u32>) -> vec2<f32> {
    return (vec2<f32>(id) + 0.5) / vec2<f32>(textureDimensions(into));
}
fn within(id: vec2<u32>) -> bool {
    return all(id < textureDimensions(into));
}
@compute @workgroup_size(8, 8)
fn cs_half(@builtin(global_invocation_id) id: vec3<u32>) {
    if (within(id.xy)) { textureStore(into, id.xy, half_at(middle(id.xy))); }
}
@compute @workgroup_size(8, 8)
fn cs_blur(@builtin(global_invocation_id) id: vec3<u32>) {
    if (!within(id.xy)) { return; }
    if (f32(id.y) < u.taps[0].w) {
        textureStore(into, id.xy, vec4<f32>(0.0));
        return;
    }
    textureStore(into, id.xy, blur_at(middle(id.xy)));
}
@compute @workgroup_size(8, 8)
fn cs_all(@builtin(global_invocation_id) id: vec3<u32>) {
    if (within(id.xy)) { textureStore(into, id.xy, all_at(middle(id.xy))); }
}
"#;

/// Pairs of taps a pass may take.
const PAIRS: usize = 16;

/// The shader, with [`LAYERS`] in it and the `steps` the GPU takes.
fn shader(steps: &str) -> String {
    let layers: Vec<String> = LAYERS
        .iter()
        .map(|l| format!("vec4<f32>({:.1}, {:.3}, {:.3}, {:.3})", if l.fades_in { 1.0 } else { 0.0 }, l.start, if l.end.is_finite() { l.end } else { 1e6 }, l.opacity))
        .collect();
    SHADER.replace("PAIRS", &PAIRS.to_string()).replace("LAYERS", &layers.join(", ")) + steps
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    band: [f32; 4],
    pass: [f32; 4],
    taps: [[f32; 4]; PAIRS],
}

/// The taps of a gaussian of `sigma` texels: two texels read at once between them, weighted as the texels are.
fn taps(sigma: f32) -> ([[f32; 4]; PAIRS], usize) {
    let g = |i: usize| (-0.5 * (i as f32 / sigma.max(0.1)).powi(2)).exp();
    let pairs = ((3.2 * sigma / 2.0).ceil() as usize).clamp(1, PAIRS);
    let total = 1.0 + 2.0 * (1..=2 * pairs).map(g).sum::<f32>();
    let mut out = [[0.0; 4]; PAIRS];
    for (i, tap) in out.iter_mut().enumerate().take(pairs) {
        let (near, far) = (2 * i + 1, 2 * i + 2);
        let both = g(near) + g(far);
        *tap = [(near as f32 * g(near) + far as f32 * g(far)) / both.max(1e-9), both / total, 0.0, 0.0];
    }
    out[0][2] = 1.0 / total;
    (out, pairs)
}

/// What the offscreen passes draw into: egui-wgpu's own texture format, in which its colours are gamma encoded.
pub(crate) const OFFSCREEN: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Smaller copies of the content, each half the size of the one before.
const COPIES: usize = 4;

/// The blurs kept as pictures: what each stands for (points; the fourth layer's with what those after it add), and which
/// copy it is made from. At a point a pixel each is two texels wide there, which a bilinear read enlarges smoothly.
const WIDE: [(f32, usize); 4] = [(LAYERS[0].sigma, 4), (LAYERS[1].sigma, 3), (LAYERS[2].sigma, 2), (4.6, 1)];

/// The pictures a pass may read.
const INPUTS: usize = 7;

/// Passes with numbers of their own: two for each of [`WIDE`], the one that puts the layers together, the window's.
const PASSES: usize = 2 * WIDE.len() + 2;

/// GPU objects of the blurred bands, kept in egui-wgpu's callback resources.
pub struct BlurResources {
    steps: Steps,
    paint: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    linear_target: bool,
    bands: HashMap<Id, Band>,
    /// Made with the pipelines (its renderer compiles one), for the first band, so its first frame does not hitch;
    /// later the renderer of a band no page draws any more, kept for the next one.
    spare: Option<Band>,
}

/// How a band's copies and blurs are made: all in one compute pass, or each drawn in a pass of its own.
enum Steps {
    Dispatched { half: wgpu::ComputePipeline, blur: wgpu::ComputePipeline, all: wgpu::ComputePipeline, into: wgpu::BindGroupLayout },
    Drawn { half: wgpu::RenderPipeline, blur: wgpu::RenderPipeline, all: wgpu::RenderPipeline },
}

/// Whether the device was given what [`Steps::Dispatched`] takes (an OpenGL one is asked for WebGL's limits: no compute).
pub(crate) fn dispatches(limits: &wgpu::Limits) -> bool {
    limits.max_storage_textures_per_shader_stage >= 1 && limits.max_compute_invocations_per_workgroup >= 64 && limits.max_compute_workgroups_per_dimension >= 1024
}

/// The layout of what a dispatch writes: one picture of [`OFFSCREEN`].
pub(crate) fn into_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("orbiters blur"), // i18n: not shown (names a graphics debugger shows)
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: OFFSCREEN, view_dimension: wgpu::TextureViewDimension::D2 },
            count: None,
        }],
    })
}

/// `target` as what a dispatch writes.
pub(crate) fn into_group(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, target: &wgpu::TextureView) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("orbiters blur"), // i18n: not shown (names a graphics debugger shows)
        layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(target) }],
    })
}

/// The pipeline of the step `entry`.
pub(crate) fn step(device: &wgpu::Device, layout: &wgpu::PipelineLayout, module: &wgpu::ShaderModule, entry: &str) -> wgpu::ComputePipeline {
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("orbiters blur"), // i18n: not shown (names a graphics debugger shows)
        layout: Some(layout),
        module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    })
}

static BLURS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A band not drawn for this many passes gives its textures back (a page left).
const FORGET_AFTER: u64 = 4;

/// One band's renderer (its own buffers: two bands drawn in one frame must not share them) and textures.
struct Band {
    renderer: egui_wgpu::Renderer,
    /// The window renderer's textures as this renderer knows them.
    mirrored: HashMap<TextureId, (Source, TextureId)>,
    /// One per pass with numbers of its own ([`PASSES`]).
    uniforms: Vec<wgpu::Buffer>,
    /// Last uniform parameters uploaded to `uniforms`, to skip redundant `queue.write_buffer` calls during scroll.
    last_uniform_key: Option<([u32; 2], u32)>,
    size: [u32; 2],
    requested_size: [u32; 2],
    targets: Option<Targets>,
    /// What the targets hold now ([`Fingerprint`]).
    shows: Option<u64>,
    /// Pre-tessellation shape fingerprint matching what `targets` hold now.
    shows_shape: Option<u64>,
    /// The pass it was last drawn in.
    pass: u64,
    /// How many times its content was blurred, and which of all bands' blurs the last one was.
    blurs: u64,
    stamp: u64,
    /// Which one of [`crate::surface`]'s pictures it was drawn with.
    toned: u64,
    /// The triangles its renderer holds, where some are drawn with such a picture: drawn again when that is another one while the
    /// shapes are as they were (a background that moves behind a page that stands still).
    kept: Vec<ClippedPrimitive>,
    kept_ppp: f32,
}

struct Targets {
    content: wgpu::TextureView,
    copies: [wgpu::TextureView; COPIES],
    copy_sizes: [[u32; 2]; COPIES],
    /// For each of [`WIDE`]: blurred along the rows, then down the columns too.
    across: [wgpu::TextureView; WIDE.len()],
    wide: [wgpu::TextureView; WIDE.len()],
    /// Every layer together: what the window paints.
    all: wgpu::TextureView,
    /// `copies`, `across`, `wide` and `all` as what a dispatch writes ([`Steps::Dispatched`]; empty when drawn).
    into: Vec<wgpu::BindGroup>,
    half_groups: [wgpu::BindGroup; COPIES],
    across_groups: [wgpu::BindGroup; WIDE.len()],
    wide_groups: [wgpu::BindGroup; WIDE.len()],
    all_group: wgpu::BindGroup,
    paint_group: wgpu::BindGroup,
}

/// Creates the pipelines for render targets of `format` (call once per renderer).
pub fn install(device: &wgpu::Device, format: wgpu::TextureFormat, msaa_samples: u32, resources: &mut egui_wgpu::CallbackResources) {
    install_as(device, format, msaa_samples, resources, dispatches(&device.limits()));
}

pub(crate) fn install_as(device: &wgpu::Device, format: wgpu::TextureFormat, msaa_samples: u32, resources: &mut egui_wgpu::CallbackResources, dispatched: bool) {
    crate::tries::put(device, resources, WHAT, move |device| made(device, format, msaa_samples, dispatched));
}

const WHAT: &str = "blur"; // i18n: not shown (the log)

/// Whether bands can be blurred: their pipelines are there, and a renderer for the next one is not being waited for.
fn there(textures: &Textures) -> bool {
    let renderer = textures.read();
    renderer.callback_resources.get::<BlurResources>().is_some() && !renderer.callback_resources.get::<Tries>().is_some_and(|t| t.waits(WHAT))
}

fn made(device: &wgpu::Device, format: wgpu::TextureFormat, msaa_samples: u32, dispatched: bool) -> BlurResources {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("orbiters blur"), source: crate::tries::text(shader(if dispatched { DISPATCHED } else { DRAWN })) }); // i18n: not shown (names a graphics debugger shows)
    let visibility = if dispatched { wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE } else { wgpu::ShaderStages::FRAGMENT };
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
    let mut entries = vec![
        wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
    ];
    entries.extend((0..INPUTS as u32).map(|i| texture(2 + i)));
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("orbiters blur"), entries: &entries }); // i18n: not shown (names a graphics debugger shows)
    let pipeline = |entry: &str, format: wgpu::TextureFormat, blend: Option<wgpu::BlendState>, samples: u32| {
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("orbiters blur"), // i18n: not shown (names a graphics debugger shows)
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("orbiters blur"), // i18n: not shown (names a graphics debugger shows)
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
        let into = into_layout(device);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("orbiters blur"), // i18n: not shown (names a graphics debugger shows)
            bind_group_layouts: &[Some(&layout), Some(&into)],
            immediate_size: 0,
        });
        let step = |entry: &str| step(device, &pipeline_layout, &module, entry);
        Steps::Dispatched { half: step("cs_half"), blur: step("cs_blur"), all: step("cs_all"), into }
    } else {
        Steps::Drawn { half: pipeline("fs_half", OFFSCREEN, None, 1), blur: pipeline("fs_blur", OFFSCREEN, None, 1), all: pipeline("fs_all", OFFSCREEN, None, 1) }
    };
    let paint = pipeline("fs_paint", format, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), msaa_samples.max(1));
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("orbiters blur"), // i18n: not shown (names a graphics debugger shows)
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        // What a blur reads past the band's edges is the band mirrored, as a browser's `backdrop-filter` does.
        address_mode_u: wgpu::AddressMode::MirrorRepeat,
        address_mode_v: wgpu::AddressMode::MirrorRepeat,
        ..Default::default()
    });
    // (Its renderer is made with the first band: a page nothing scrolls in pays nothing for it.)
    BlurResources { steps, paint, layout, sampler, linear_target: format.is_srgb(), bands: HashMap::new(), spare: None }
}

/// Immediately releases all blur render targets and mirrored texture references (e.g. when the window is minimized,
/// occluded, or unfocused in VR). Returns how many bands released GPU memory.
pub fn shed_all(resources: &mut egui_wgpu::CallbackResources) -> usize {
    let Some(res) = resources.get_mut::<BlurResources>() else { return 0 };
    let mut freed = 0;
    for (_, mut band) in res.bands.drain() {
        if band.targets.is_some() || !band.mirrored.is_empty() {
            freed += 1;
        }
        band.release();
        if res.spare.is_none() {
            res.spare = Some(band);
        }
    }
    if let Some(spare) = res.spare.as_mut() {
        if spare.targets.is_some() || !spare.mirrored.is_empty() {
            freed += 1;
            spare.release();
        }
    }
    freed
}

/// Immediately releases blur bands that were not painted on `current_pass` (e.g. right after leaving a scrolled page).
pub fn shed_unused(resources: &mut egui_wgpu::CallbackResources, current_pass: u64) -> usize {
    let Some(res) = resources.get_mut::<BlurResources>() else { return 0 };
    let stale: Vec<Id> = res.bands.iter().filter(|(_, b)| b.pass < current_pass).map(|(id, _)| *id).collect();
    let mut count = stale.len();
    for id in stale {
        if let Some(mut band) = res.bands.remove(&id) {
            band.release();
        }
    }
    if res.bands.is_empty() && res.spare.is_some() {
        if let Some(mut spare) = res.spare.take() {
            spare.release();
        }
        count += 1;
    }
    count
}

impl Band {
    fn new(device: &wgpu::Device) -> Self {
        let renderer = egui_wgpu::Renderer::new(device, OFFSCREEN, egui_wgpu::RendererOptions { msaa_samples: 1, dithering: false, ..Default::default() });
        let uniforms = (0..PASSES)
            .map(|_| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("orbiters blur uniforms"), // i18n: not shown (names a graphics debugger shows)
                    size: std::mem::size_of::<Uniforms>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            })
            .collect();
        Self {
            renderer,
            mirrored: HashMap::new(),
            uniforms,
            last_uniform_key: None,
            size: [0, 0],
            requested_size: [0, 0],
            targets: None,
            shows: None,
            shows_shape: None,
            pass: 0,
            blurs: 0,
            stamp: 0,
            toned: 0,
            kept: Vec::new(),
            kept_ppp: 1.0,
        }
    }

    /// Knows exactly this frame's textures (a texture the window renderer replaced is registered again); true when
    /// that changed anything.
    fn mirror(&mut self, device: &wgpu::Device, textures: &[(TextureId, Source, TextureOptions)]) -> bool {
        if self.mirrored.len() == textures.len()
            && textures.iter().all(|(id, t, _)| self.mirrored.get(id).is_some_and(|(m, _)| m == t))
        {
            return false;
        }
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

    /// Gives its textures back, keeping the renderer (and its compiled pipeline) for another band.
    fn release(&mut self) {
        for (_, (_, mine)) in self.mirrored.drain() {
            self.renderer.free_texture(&mine);
        }
        self.targets = None;
        self.kept = Vec::new();
        self.shows = None;
        self.shows_shape = None;
        self.last_uniform_key = None;
        self.size = [0, 0];
        self.requested_size = [0, 0];
    }

    fn resize(&mut self, device: &wgpu::Device, res: &BlurResources, size: [u32; 2]) {
        if self.size == size && self.targets.is_some() {
            return;
        }
        self.size = size;
        self.shows = None;
        self.shows_shape = None;
        self.last_uniform_key = None;
        let made = match &res.steps {
            Steps::Dispatched { .. } => wgpu::TextureUsages::STORAGE_BINDING,
            Steps::Drawn { .. } => wgpu::TextureUsages::RENDER_ATTACHMENT,
        };
        let view = |dim: [u32; 2], made: wgpu::TextureUsages| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("orbiters blur"), // i18n: not shown (names a graphics debugger shows)
                    size: wgpu::Extent3d { width: dim[0].max(1), height: dim[1].max(1), depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: OFFSCREEN,
                    usage: made | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let copy_sizes: [[u32; 2]; COPIES] = std::array::from_fn(|i| size.map(|v| v.div_ceil(2 << i).max(1)));
        let content = view(size, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let copies = copy_sizes.map(|dim| view(dim, made));
        let across = WIDE.map(|(_, copy)| view(copy_sizes[copy - 1], made));
        let wide = WIDE.map(|(_, copy)| view(copy_sizes[copy - 1], made));
        let all = view(size, made);
        let into = match &res.steps {
            Steps::Dispatched { into, .. } => copies
                .iter()
                .chain(&across)
                .chain(&wide)
                .chain([&all])
                .map(|target| into_group(device, into, target))
                .collect(),
            Steps::Drawn { .. } => Vec::new(),
        };
        // An input a pass does not read still needs a picture: one no pass draws into while bound (its own first one).
        let group = |uniforms: &wgpu::Buffer, inputs: &[&wgpu::TextureView]| {
            let mut entries = vec![
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&res.sampler) },
            ];
            entries.extend((0..INPUTS).map(|i| wgpu::BindGroupEntry { binding: 2 + i as u32, resource: wgpu::BindingResource::TextureView(inputs.get(i).unwrap_or(&inputs[0])) }));
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("orbiters blur"), layout: &res.layout, entries: &entries }) // i18n: not shown (names a graphics debugger shows)
        };
        let half_groups = std::array::from_fn(|i| group(&self.uniforms[0], &[if i == 0 { &content } else { &copies[i - 1] }]));
        let across_groups = std::array::from_fn(|i| {
            let mut inputs = vec![&copies[WIDE[i].1 - 1]];
            inputs.extend(&wide[..i]);
            group(&self.uniforms[2 * i], &inputs)
        });
        let wide_groups = std::array::from_fn(|i| group(&self.uniforms[2 * i + 1], &[&across[i]]));
        let all_group = group(&self.uniforms[PASSES - 2], &[&content, &wide[0], &wide[1], &wide[2], &wide[3], &copies[0], &copies[1]]);
        let paint_group = group(&self.uniforms[PASSES - 1], &[&all]);
        self.targets = Some(Targets { content, copies, copy_sizes, across, wide, all, into, half_groups, across_groups, wide_groups, all_group, paint_group });
    }

    /// The numbers of each pass, sent when the band's size or the screen's density changed. `bar` is where the bar's top is
    /// in the band (pixels).
    fn numbers(&mut self, queue: &wgpu::Queue, ppp: f32, bar: f32, linear_target: bool) {
        let key = (self.size, ppp.to_bits());
        let Some(t) = self.targets.as_ref().filter(|_| self.last_uniform_key != Some(key)) else { return };
        let band = [self.size[0] as f32, self.size[1] as f32, bar, ppp];
        let send = |i: usize, pass: [f32; 4], taps: [[f32; 4]; PAIRS]| queue.write_buffer(&self.uniforms[i], 0, bytemuck::bytes_of(&Uniforms { band, pass, taps }));
        for (i, (sigma, copy)) in WIDE.into_iter().enumerate() {
            // Without the blur of making the copy smaller and of enlarging the result.
            let across = sigma * ppp / (1 << copy) as f32;
            let (mut taps, pairs) = taps((across * across - 0.25).max(0.25).sqrt());
            let [across_from, wide_from] = first_rows(i, bar, ppp, t.copy_sizes[copy - 1][1]);
            let [w, h] = t.copy_sizes[copy - 1].map(|v| v as f32);
            taps[0][3] = across_from as f32;
            send(2 * i, [1.0 / w, 0.0, i as f32, pairs as f32], taps);
            taps[0][3] = wide_from as f32;
            send(2 * i + 1, [0.0, 1.0 / h, 0.0, pairs as f32], taps);
        }
        send(PASSES - 2, [0.0; 4], [[0.0; 4]; PAIRS]);
        send(PASSES - 1, [0.0, 0.0, 0.0, if linear_target { 1.0 } else { 0.0 }], [[0.0; 4]; PAIRS]);
        self.last_uniform_key = Some(key);
    }

    /// Draws `primitives`, which its renderer holds, and blurs that.
    fn redraw(&mut self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, steps: &Steps, primitives: &[ClippedPrimitive], screen: &egui_wgpu::ScreenDescriptor, linear_target: bool) {
        let ppp = screen.pixels_per_point;
        let bar = self.size[1] as f32 - BAR * ppp;
        self.numbers(queue, ppp, bar, linear_target);
        if let Some(t) = &self.targets {
            self.renderer.render(&mut begin(encoder, &t.content), primitives, screen);
            match steps {
                Steps::Dispatched { half, blur, all, .. } => {
                    let mut p = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("orbiters blur"), timestamp_writes: None }); // i18n: not shown (names a graphics debugger shows)
                    // `into` holds the copies, then the blurs along the rows, those down the columns, and all together.
                    let mut run = |pipeline: &wgpu::ComputePipeline, group: &wgpu::BindGroup, into: usize, dim: [u32; 2]| {
                        p.set_pipeline(pipeline);
                        p.set_bind_group(0, group, &[]);
                        p.set_bind_group(1, &t.into[into], &[]);
                        p.dispatch_workgroups(dim[0].div_ceil(8), dim[1].div_ceil(8), 1);
                    };
                    for (i, (group, dim)) in t.half_groups.iter().zip(t.copy_sizes).enumerate() {
                        run(half, group, i, dim);
                    }
                    for (i, (_, copy)) in WIDE.into_iter().enumerate() {
                        let dim = t.copy_sizes[copy - 1];
                        run(blur, &t.across_groups[i], COPIES + i, dim);
                        run(blur, &t.wide_groups[i], COPIES + WIDE.len() + i, dim);
                    }
                    run(all, &t.all_group, COPIES + 2 * WIDE.len(), self.size);
                }
                Steps::Drawn { half, blur, all } => {
                    // `from`: nothing above that row (of `dim`'s) is read.
                    let mut run = |pipeline: &wgpu::RenderPipeline, group: &wgpu::BindGroup, target: &wgpu::TextureView, dim: [u32; 2], from: u32| {
                        let mut p = begin(encoder, target);
                        p.set_scissor_rect(0, from, dim[0], dim[1] - from);
                        p.set_pipeline(pipeline);
                        p.set_bind_group(0, group, &[]);
                        p.draw(0..3, 0..1);
                    };
                    for ((group, copy), dim) in t.half_groups.iter().zip(&t.copies).zip(t.copy_sizes) {
                        run(half, group, copy, dim, 0);
                    }
                    for (i, (_, copy)) in WIDE.into_iter().enumerate() {
                        let dim = t.copy_sizes[copy - 1];
                        let [across_from, wide_from] = first_rows(i, bar, ppp, dim[1]);
                        run(blur, &t.across_groups[i], &t.across[i], dim, across_from);
                        run(blur, &t.wide_groups[i], &t.wide[i], dim, wide_from);
                    }
                    run(all, &t.all_group, &t.all, self.size, 0);
                }
            }
            self.blurs += 1;
            self.stamp = BLURS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// The first rows [`WIDE`]'s blur `i` is needed from (in a copy `rows` high), along the rows then down the columns. Above the
/// bar's top (`bar` pixels down) only the first layer shows: the others are made from there down.
fn first_rows(i: usize, bar: f32, ppp: f32, rows: u32) -> [u32; 2] {
    let (sigma, copy) = WIDE[i];
    let scale = (1 << copy) as f32;
    let top = if i == 0 { 0.0 } else { bar / scale - 2.0 };
    [top - 3.3 * sigma * ppp / scale, top].map(|from| (from.max(0.0) as u32).min(rows - 1))
}

/// The sampler egui-wgpu makes for these options.
pub(crate) fn sampler(o: TextureOptions) -> wgpu::SamplerDescriptor<'static> {
    let filter = |f| match f {
        TextureFilter::Nearest => wgpu::FilterMode::Nearest,
        TextureFilter::Linear => wgpu::FilterMode::Linear,
    };
    let address = match o.wrap_mode {
        TextureWrapMode::ClampToEdge => wgpu::AddressMode::ClampToEdge,
        TextureWrapMode::Repeat => wgpu::AddressMode::Repeat,
        TextureWrapMode::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
    };
    wgpu::SamplerDescriptor {
        label: Some("orbiters blur mirror"), // i18n: not shown (names a graphics debugger shows)
        mag_filter: filter(o.magnification),
        min_filter: filter(o.minification),
        address_mode_u: address,
        address_mode_v: address,
        ..Default::default()
    }
}

struct BlurCallback {
    id: Id,
    /// The copies, tessellated in band coordinates (empty when `cached` is true); taken mutably in `prepare` to avoid
    /// deep-cloning every `egui::Mesh` just to rewrite `texture_id`.
    primitives: egui::mutex::Mutex<Vec<ClippedPrimitive>>,
    textures: Vec<(TextureId, Source, TextureOptions)>,
    /// The band in pixels.
    size: [u32; 2],
    ppp: f32,
    /// What the copies sum up to ([`Fingerprint`]).
    fingerprint: u64,
    /// Pre-tessellation shape fingerprint when all shapes in the band were hashable.
    shape_fingerprint: Option<u64>,
    /// True when pre-tessellation fingerprint matched the cached band: skip tessellation, mirror, and blur passes.
    cached: bool,
    /// The pass it was made in.
    pass: u64,
    /// Something that sits on the band shows what passes under it: where that is drawn for it.
    heads: Option<crate::surface::OnHead>,
}

impl BlurCallback {
    /// Draws what surfaces on the band are drawn with, where it is another picture by now ([`crate::glass::tone_head`]).
    fn on_heads(&self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, resources: &mut egui_wgpu::CallbackResources) {
        let Some(heads) = &self.heads else { return };
        let Some((blurs, soft, clear)) = resources.get::<BlurResources>().and_then(|r| r.bands.get(&self.id)).and_then(|b| Some((b.stamp, b.targets.as_ref()?.wide[0].clone(), b.targets.as_ref()?.wide[WIDE.len() - 1].clone()))) else { return };
        crate::glass::tone_head(device, queue, encoder, resources, heads, self.id, blurs, [&soft, &clear], self.size[1] as f32 / self.ppp - BAR);
    }
}

/// The renderer of a new band. None where it is refused (it compiles a pipeline of its own): the heads are plain until there is one.
fn renderer(device: &wgpu::Device, resources: &mut egui_wgpu::CallbackResources) -> Option<Band> {
    if Tries::of(resources).waits(WHAT) {
        return None;
    }
    let device = device.clone();
    Tries::first(resources, WHAT, move || {
        let band = crate::tries::make(&device, || Band::new(&device))?;
        Ok(Box::new(move |r: &mut egui_wgpu::CallbackResources| {
            if let Some(res) = r.get_mut::<BlurResources>() {
                res.spare = Some(band);
            }
        }))
    });
    resources.get_mut::<BlurResources>()?.spare.take()
}

/// Lets go of the textures of bands no longer drawn; one renderer is kept for the next band.
fn forget_old(res: &mut BlurResources, pass: u64) {
    let old: Vec<Id> = res.bands.iter().filter(|(_, b)| b.pass + FORGET_AFTER < pass).map(|(id, _)| *id).collect();
    for id in old {
        if let Some(mut band) = res.bands.remove(&id) {
            band.release();
            if res.spare.is_none() {
                res.spare = Some(band);
            }
        }
    }
}

fn begin(encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) -> wgpu::RenderPass<'static> {
    encoder
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("orbiters blur"), // i18n: not shown (names a graphics debugger shows)
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
            multiview_mask: None,
        })
        .forget_lifetime()
}

impl egui_wgpu::CallbackTrait for BlurCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let toned = crate::glass::toned_now(resources);
        let Some(res) = resources.get_mut::<BlurResources>() else { return Vec::new() };
        forget_old(res, self.pass);
        if self.cached {
            if let Some(band) = res.bands.get_mut(&self.id) {
                if band.shows_shape == self.shape_fingerprint && band.requested_size == self.size && band.targets.is_some() {
                    band.pass = self.pass;
                    if !band.kept.is_empty() && band.mirrored.keys().any(|id| toned.holds(id) && !toned.same(id, band.toned)) {
                        let kept = std::mem::take(&mut band.kept);
                        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: band.size, pixels_per_point: band.kept_ppp };
                        band.redraw(queue, encoder, &res.steps, &kept, &screen, res.linear_target);
                        (band.kept, band.toned) = (kept, toned.version);
                    }
                }
            }
            self.on_heads(device, queue, encoder, resources);
            return Vec::new();
        }
        let Some(mut band) = res.bands.remove(&self.id).or_else(|| res.spare.take()).or_else(|| renderer(device, resources)) else { return Vec::new() };
        let Some(res) = resources.get_mut::<BlurResources>() else { return Vec::new() };
        band.pass = self.pass;
        band.requested_size = self.size;
        // A band wider or taller than a texture can be (a window across several monitors) is blurred at a lower
        // density instead of failing validation.
        let limit = device.limits().max_texture_dimension_2d.max(1) as f32;
        let k = (limit / self.size[0].max(1) as f32).min(limit / self.size[1].max(1) as f32).min(1.0);
        let size = self.size.map(|v| ((v as f32 * k).floor() as u32).max(1));
        let ppp = self.ppp * k;
        let textures_changed = band.mirror(device, &self.textures);
        band.resize(device, res, size);
        let redrawn = self.textures.iter().any(|(id, t, _)| matches!(t, Source::Native(_)) && !toned.same(id, band.toned));
        if !textures_changed && !redrawn && band.shows == Some(self.fingerprint) && band.targets.is_some() {
            // Nothing under the band changed: last frame's blur is still right.
            band.shows_shape = self.shape_fingerprint;
            res.bands.insert(self.id, band);
            self.on_heads(device, queue, encoder, resources);
            return Vec::new();
        }
        // Rewrite texture IDs in place (zero vertex/index Vec cloning!).
        let mut primitives = std::mem::take(&mut *self.primitives.lock());
        primitives.retain_mut(|p| match &mut p.primitive {
            Primitive::Mesh(m) => {
                if let Some((_, mine)) = band.mirrored.get(&m.texture_id) {
                    m.texture_id = *mine;
                    true
                } else {
                    false
                }
            }
            Primitive::Callback(_) => false,
        });
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: ppp };
        let commands = band.renderer.update_buffers(device, queue, encoder, &primitives, &screen);
        band.redraw(queue, encoder, &res.steps, &primitives, &screen, res.linear_target);
        if band.targets.is_some() {
            band.shows = Some(self.fingerprint);
            band.shows_shape = self.shape_fingerprint;
            band.toned = toned.version;
        }
        let toned_in_it = self.textures.iter().any(|(id, ..)| toned.holds(id));
        (band.kept, band.kept_ppp) = (if toned_in_it { primitives } else { Vec::new() }, ppp);
        res.bands.insert(self.id, band);
        self.on_heads(device, queue, encoder, resources);
        commands
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let Some(res) = resources.get::<BlurResources>() else { return };
        let Some(t) = res.bands.get(&self.id).and_then(|b| b.targets.as_ref()) else { return };
        pass.set_pipeline(&res.paint);
        pass.set_bind_group(0, &t.paint_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
#[path = "blur_tests.rs"]
mod tests;
