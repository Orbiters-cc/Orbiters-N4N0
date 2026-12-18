//! Progressive blur where scrolled content passes under a bar (the title bar, a sticky header), like the website's
//! navigation bar with its stacked backdrop filters. egui cannot read back what it drew, so the shapes reaching
//! into the band are drawn a second time offscreen, with the window's own textures, then blurred more the nearer
//! they are to the band's top edge, and painted in place of the sharp ones. A band whose content, size and look
//! are what they were last frame is not blurred again: its last result is painted.

use egui::epaint::emath::TSTransform;
use egui::epaint::textures::{TextureFilter, TextureOptions, TextureWrapMode};
use egui::epaint::{ClippedPrimitive, Primitive, TextureId};
use egui::layers::ShapeIdx;
use egui::{pos2, Id, Rect, Shape, Ui};
use egui_wgpu::wgpu;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// How a band looks.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// Blur (gaussian sigma, points) at the band's top edge, easing out to none at its bottom edge.
    pub blur: f32,
    /// Points from the top edge that keep the full blur, darkening and fading before the ease out.
    pub solid: f32,
    /// How much darker content gets at the top edge (0 to 1), easing out the same way.
    pub darken: f32,
    /// How much of it fades away at the top edge (0 to 1): 1 under a sticky header, so that nothing is cut.
    pub fade: f32,
}

/// The renderer that holds the textures the shapes use: the window's, or an offscreen one.
pub type Textures = Arc<egui::mutex::RwLock<egui_wgpu::Renderer>>;

/// Points of content below the band that are drawn offscreen too, for the blur near the bottom edge to reach.
const MARGIN: f32 = 8.0;

/// The index the next shape of `ui`'s layer gets: where the content to blur starts.
pub fn next_shape(ui: &Ui) -> ShapeIdx {
    ui.ctx().graphics_mut(|g| g.entry(ui.layer_id()).next_idx())
}

/// Takes the shapes `from..` of `ui`'s layer out of `band` (their clip ends at its bottom edge) and paints a
/// progressively blurred copy of what they drew there instead. Call it after the content and before what sits on
/// the band (the bar's text and buttons). `id` names the band's GPU objects: keep it stable, and give each band
/// drawn in a frame its own (two sharing one would blur with each other's targets).
pub fn under(ui: &Ui, id: Id, textures: &Textures, from: ShapeIdx, band: Rect, look: Look) {
    let ctx = ui.ctx();
    let ppp = ctx.pixels_per_point();
    // On whole pixels, so the copy rasterizes exactly as the sharp content it continues.
    let snap = |p: egui::Pos2| pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp);
    let band = Rect::from_min_max(snap(band.min), snap(band.max));
    if band.width() < 1.0 || band.height() < 1.0 {
        return;
    }
    if crate::is_optimized() {
        // Optimized mode: skip offscreen GPU render + multi-pass Gaussian blur pyramid completely.
        // Clip scrolled content cleanly at the header bottom and draw a lightweight translucent header bar.
        ctx.graphics_mut(|g| {
            let list = g.entry(ui.layer_id());
            for i in from.0..list.next_idx().0 {
                list.mutate_shape(ShapeIdx(i), |s| {
                    if s.clip_rect.intersects(band) {
                        s.clip_rect.min.y = s.clip_rect.min.y.max(band.max.y);
                    }
                });
            }
        });
        if look.fade > 0.0 || look.darken > 0.0 {
            let a = (0.86 + 0.08 * look.darken.max(look.fade)).clamp(0.0, 0.96);
            ui.painter().rect_filled(band, 0.0, crate::theme::alpha(crate::theme::ink_950(), a));
        }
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
    if atlas_changing(ctx, textures) {
        // Text laid out this frame points into a font atlas the renderer gets only after this frame: blurred with
        // the one it has, it would come out garbled. The content stays sharp for this one frame.
        return;
    }
    let reach = Rect::from_min_max(band.min, pos2(band.max.x, band.max.y + MARGIN));
    let size = [(band.width() * ppp).round() as u32, (reach.height() * ppp).round() as u32];
    let band_px = (band.height() * ppp).round();
    let pass = ctx.cumulative_pass_nr();
    if hits_empty_and_fast(ctx, ui.layer_id(), from, band, reach, size, band_px, ppp, look, id, textures, pass, ui) {
        return;
    }
}

/// Inner body of [`under`] using thread-local scratch buffers to eliminate per-frame `Vec` heap allocations.
#[allow(clippy::too_many_arguments)]
fn hits_empty_and_fast(
    ctx: &egui::Context,
    layer_id: egui::LayerId,
    from: ShapeIdx,
    band: Rect,
    reach: Rect,
    size: [u32; 2],
    band_px: f32,
    ppp: f32,
    look: Look,
    id: Id,
    textures: &Textures,
    pass: u64,
    ui: &Ui,
) -> bool {
    thread_local! {
        static SCRATCH: std::cell::RefCell<(Vec<(ShapeIdx, Rect)>, Vec<TextureId>)> = const { std::cell::RefCell::new((Vec::new(), Vec::new())) };
    }
    let to_band = TSTransform::from_translation(-band.min.to_vec2());
    let mut shape_h = Fingerprint::default();
    (
        size,
        band_px.to_bits(),
        ppp.to_bits(),
        [band.min.x, band.min.y].map(f32::to_bits),
        [look.blur, look.solid, look.darken, look.fade].map(f32::to_bits),
    )
        .hash(&mut shape_h);
    let mut shape_hashable = true;

    SCRATCH.with(|cell| {
        let (hits, tex_ids) = &mut *cell.borrow_mut();
        hits.clear();
        tex_ids.clear();

        ctx.graphics_mut(|g| {
            let list = g.entry(layer_id);
            for i in from.0..list.next_idx().0 {
                let idx = ShapeIdx(i);
                list.mutate_shape(idx, |s| {
                    if !s.clip_rect.intersects(band) {
                        return;
                    }
                    if !s.shape.visual_bounding_rect().intersect(s.clip_rect).intersects(band) {
                        return;
                    }
                    // GPU content of its own (a 3D view) is not drawn again: it ends at the band.
                    if !matches!(s.shape, Shape::Callback(_)) {
                        let clipped = s.clip_rect.intersect(reach);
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
            return true;
        }

        debug_assert!(look.solid < band.height(), "the plateau must end inside the band");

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
                        && tex_ids.iter().all(|tid| match (b.mirrored.get(tid), renderer.texture(tid).and_then(|t| t.texture.as_ref())) {
                            (Some((mirrored, _)), Some(cur)) => mirrored == cur,
                            (None, None) => true,
                            _ => false,
                        })
                });
            drop(renderer);
            if cache_hit {
                let callback = BlurCallback {
                    id,
                    primitives: egui::mutex::Mutex::new(Vec::new()),
                    textures: Vec::new(),
                    size,
                    band_px,
                    ppp,
                    look,
                    fingerprint: shape_fp,
                    shape_fingerprint: Some(shape_fp),
                    cached: true,
                    pass,
                };
                ui.painter().add(egui_wgpu::Callback::new_paint_callback(band, callback));
                return true;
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
        let tess_ppp = if look.blur >= 4.0 { ppp * 0.5 } else { ppp };
        let primitives = ctx.tessellate(copies, tess_ppp);
        let mut used: Vec<(TextureId, wgpu::Texture, TextureOptions)> = Vec::new();
        {
            let renderer = textures.read();
            for p in &primitives {
                if let Primitive::Mesh(m) = &p.primitive {
                    if used.iter().any(|(id, _, _)| *id == m.texture_id) {
                        continue;
                    }
                    if let Some(egui_wgpu::Texture { texture: Some(t), options: Some(o), .. }) = renderer.texture(&m.texture_id) {
                        used.push((m.texture_id, t.clone(), *o));
                    }
                }
            }
        }
        let shape_fp = shape_hashable.then(|| shape_h.finish());
        let fingerprint = match shape_fp {
            Some(fp) => fp,
            None => {
                let mut h = Fingerprint::default();
                (size, band_px.to_bits(), ppp.to_bits(), [look.blur, look.solid, look.darken, look.fade].map(f32::to_bits)).hash(&mut h);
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
        let callback = BlurCallback {
            id,
            primitives: egui::mutex::Mutex::new(primitives),
            textures: used,
            size,
            band_px,
            ppp,
            look,
            fingerprint,
            shape_fingerprint: shape_fp,
            cached: false,
            pass,
        };
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(band, callback));
        true
    })
}

fn push_tex_id(tex_ids: &mut Vec<TextureId>, tid: TextureId) {
    if !tex_ids.contains(&tid) {
        tex_ids.push(tid);
    }
}

/// Fast pre-tessellation shape fingerprint: hashes all geometry/visual fields of common egui shapes
/// without cloning or tessellating them. Returns `false` if an exotic shape (e.g. closure-colored UV
/// stroke or bezier) requires falling back to tessellated mesh fingerprinting.
fn hash_shape(h: &mut Fingerprint, shape: &Shape, tex_ids: &mut Vec<TextureId>) -> bool {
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
    // Offscreen size (pixels), band height (pixels), plateau height (pixels).
    size: vec4<f32>,
    // Strongest blur (pixels), darken, fade, linear target (1).
    look: vec4<f32>,
    // This blur pass: direction (0 across, 1 down), gaussian sigma (pixels).
    pass_: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var samp: sampler;
// What a blur pass reads; the sharp content for the composite.
@group(0) @binding(2) var src: texture_2d<f32>;
// The composite's 2 pyramid levels (quarter, eighth when content is half-res; half, quarter otherwise).
@group(0) @binding(3) var level1: texture_2d<f32>;
@group(0) @binding(4) var level2: texture_2d<f32>;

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

// One direction of a gaussian: branchless 5-tap bilinear fast path for level-local sigmas <= 1.85 px (zero exp/loop).
@fragment
fn fs_blur(in: V) -> @location(0) vec4<f32> {
    let sigma = max(u.pass_.y, 1e-3);
    let dir = select(vec2<f32>(1.0 / u.size.x, 0.0), vec2<f32>(0.0, 1.0 / u.size.y), u.pass_.x > 0.5);
    if (sigma <= 1.85) {
        let s = sigma * 0.6666667;
        let o1 = dir * (1.3846154 * s);
        let o2 = dir * (3.2307692 * s);
        return textureSampleLevel(src, samp, in.uv, 0.0) * 0.2270270
            + (textureSampleLevel(src, samp, in.uv + o1, 0.0) + textureSampleLevel(src, samp, in.uv - o1, 0.0)) * 0.3162162
            + (textureSampleLevel(src, samp, in.uv + o2, 0.0) + textureSampleLevel(src, samp, in.uv - o2, 0.0)) * 0.0702703;
    }
    let reach = 3.0 * sigma;
    // Bilinear taps at most a pixel and a half apart.
    let taps = clamp(ceil(reach / 1.5), 1.0, 48.0);
    let step = reach / taps;
    let inv = -0.5 / (sigma * sigma);
    var sum = textureSampleLevel(src, samp, in.uv, 0.0);
    var weight = 1.0;
    for (var k = 1.0; k <= taps; k += 1.0) {
        let d = k * step;
        let w = exp(d * d * inv);
        sum += w * (textureSampleLevel(src, samp, in.uv + dir * d, 0.0) + textureSampleLevel(src, samp, in.uv - dir * d, 0.0));
        weight += 2.0 * w;
    }
    return sum / weight;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

// The band over the window (premultiplied): each row as blurred, darker and fainter as its depth under the top edge
// asks (full through the plateau, easing out to nothing at the bottom edge), sampling only the 1 or 2 levels needed.
@fragment
fn fs_composite(in: V) -> @location(0) vec4<f32> {
    let uv = in.uv * u.size.xy;
    let depth = 1.0 - smoothstep(u.size.w, u.size.z, in.uv.y * u.size.z);
    var c: vec4<f32>;
    if (depth >= 0.9999) {
        // Solid plateau (~75% of the band): only level 2 is needed (1 fetch instead of 3).
        c = textureSampleLevel(level2, samp, uv, 0.0);
    } else if (depth <= 0.5) {
        let c0 = textureSampleLevel(src, samp, uv, 0.0);
        let c1 = textureSampleLevel(level1, samp, uv, 0.0);
        c = mix(c0, c1, clamp(depth * 2.0, 0.0, 1.0));
    } else {
        let c1 = textureSampleLevel(level1, samp, uv, 0.0);
        let c2 = textureSampleLevel(level2, samp, uv, 0.0);
        c = mix(c1, c2, clamp((depth - 0.5) * 2.0, 0.0, 1.0));
    }
    c = vec4<f32>(c.rgb * (1.0 - u.look.y * depth), c.a) * (1.0 - u.look.z * depth);
    if (u.look.w > 0.5 && c.a > 0.0) {
        c = vec4<f32>(srgb_to_linear(c.rgb / c.a) * c.a, c.a);
    }
    return c;
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    size: [f32; 4],
    look: [f32; 4],
    pass: [f32; 4],
}

/// What the offscreen passes draw into: egui-wgpu's own texture format, in which its colours are gamma encoded.
pub(crate) const OFFSCREEN: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Blur levels (quarter + eighth when content is half-res; half + quarter otherwise): 5 passes total instead of 7+.
const LEVELS: usize = 2;

/// The sigma each level adds to the one before it (fractions of the strongest): level 0 holds 0.5, level 1 holds 1.0
/// (gaussians add in squares: sqrt(1 - 0.25) = 0.8660254).
fn level_steps() -> [f32; LEVELS] {
    [0.5, 0.866_025_4]
}

/// GPU objects of the blurred bands, kept in egui-wgpu's callback resources.
pub struct BlurResources {
    blur: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    blur_layout: wgpu::BindGroupLayout,
    composite_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    linear_target: bool,
    bands: HashMap<Id, Band>,
    /// Made with the pipelines (its renderer compiles one), for the first band, so its first frame does not hitch;
    /// later the renderer of a band no page draws any more, kept for the next one.
    spare: Option<Band>,
}

/// A band not drawn for this many passes gives its textures back (a page left).
const FORGET_AFTER: u64 = 4;

/// One band's renderer (its own buffers: two bands drawn in one frame must not share them) and textures.
struct Band {
    renderer: egui_wgpu::Renderer,
    /// The window renderer's textures as this renderer knows them.
    mirrored: HashMap<TextureId, (wgpu::Texture, TextureId)>,
    /// Two per level (across, down), then the composite's.
    uniforms: Vec<wgpu::Buffer>,
    /// Last uniform parameters uploaded to `uniforms`, to skip redundant `queue.write_buffer` calls during scroll.
    last_uniform_key: Option<([u32; 2], bool, u32, u32, [u32; 4])>,
    size: [u32; 2],
    half_res: bool,
    requested_size: [u32; 2],
    targets: Option<Targets>,
    /// What the targets hold now ([`Fingerprint`]).
    shows: Option<u64>,
    /// Pre-tessellation shape fingerprint matching what `targets` hold now.
    shows_shape: Option<u64>,
    /// The pass it was last drawn in.
    pass: u64,
}

struct Targets {
    /// Content (half-res when `blur >= 4.0`, full-res otherwise), per-level horizontal scratch textures, and the 2 blur levels.
    content: wgpu::TextureView,
    content_size: [u32; 2],
    across: [wgpu::TextureView; LEVELS],
    levels: [wgpu::TextureView; LEVELS],
    level_sizes: [[u32; 2]; LEVELS],
    /// Per level: across (reads the level before, or the content), down (reads the matching scale's across pass).
    passes: Vec<wgpu::BindGroup>,
    composite: wgpu::BindGroup,
}

/// Creates the pipelines for render targets of `format` (call once per renderer).
pub fn install(device: &wgpu::Device, format: wgpu::TextureFormat, msaa_samples: u32, resources: &mut egui_wgpu::CallbackResources) {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("orbiters blur"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) }); // i18n: not shown (names a graphics debugger shows)
    let texture = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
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
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
        texture(2),
    ];
    let blur_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("orbiters blur pass"), entries: &common }); // i18n: not shown (names a graphics debugger shows)
    let mut entries = common.to_vec();
    entries.extend((0..LEVELS as u32).map(|i| texture(3 + i)));
    let composite_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("orbiters blur composite"), entries: &entries }); // i18n: not shown (names a graphics debugger shows)
    let pipeline = |layout: &wgpu::BindGroupLayout, entry: &str, format: wgpu::TextureFormat, blend: Option<wgpu::BlendState>, samples: u32| {
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("orbiters blur"), // i18n: not shown (names a graphics debugger shows)
            bind_group_layouts: &[Some(layout)],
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
    let blur = pipeline(&blur_layout, "fs_blur", OFFSCREEN, None, 1);
    let composite = pipeline(&composite_layout, "fs_composite", format, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), msaa_samples.max(1));
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("orbiters blur"), // i18n: not shown (names a graphics debugger shows)
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    // Created lazily on first scroll band so un-scrolled pages pay zero VRAM/renderer overhead.
    resources.insert(BlurResources { blur, composite, blur_layout, composite_layout, sampler, linear_target: format.is_srgb(), bands: HashMap::new(), spare: None });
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
        let uniforms = (0..2 * LEVELS + 1)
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
            half_res: false,
            requested_size: [0, 0],
            targets: None,
            shows: None,
            shows_shape: None,
            pass: 0,
        }
    }

    /// Knows exactly this frame's textures (a texture the window renderer replaced is registered again); true when
    /// that changed anything.
    fn mirror(&mut self, device: &wgpu::Device, textures: &[(TextureId, wgpu::Texture, TextureOptions)]) -> bool {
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
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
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
        self.shows = None;
        self.shows_shape = None;
        self.last_uniform_key = None;
        self.size = [0, 0];
        self.half_res = false;
        self.requested_size = [0, 0];
    }

    fn resize(&mut self, device: &wgpu::Device, res: &BlurResources, size: [u32; 2], half_res: bool) {
        if self.size == size && self.half_res == half_res && self.targets.is_some() {
            return;
        }
        self.size = size;
        self.half_res = half_res;
        self.shows = None;
        self.shows_shape = None;
        self.last_uniform_key = None;
        let view = |dim: [u32; 2]| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("orbiters blur"), // i18n: not shown (names a graphics debugger shows)
                    size: wgpu::Extent3d { width: dim[0].max(1), height: dim[1].max(1), depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: OFFSCREEN,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let half = [size[0].div_ceil(2).max(1), size[1].div_ceil(2).max(1)];
        let quarter = [half[0].div_ceil(2).max(1), half[1].div_ceil(2).max(1)];
        let eighth = [quarter[0].div_ceil(2).max(1), quarter[1].div_ceil(2).max(1)];
        let (content_size, level_sizes) = if half_res { (half, [quarter, eighth]) } else { (size, [half, quarter]) };
        let content = view(content_size);
        let across: [wgpu::TextureView; LEVELS] = std::array::from_fn(|k| view(level_sizes[k]));
        let levels: [wgpu::TextureView; LEVELS] = std::array::from_fn(|k| view(level_sizes[k]));
        let group = |layout: &wgpu::BindGroupLayout, uniforms: &wgpu::Buffer, textures: &[&wgpu::TextureView]| {
            let mut entries = vec![
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&res.sampler) },
            ];
            entries.extend(
                textures.iter().enumerate().map(|(i, t)| wgpu::BindGroupEntry { binding: 2 + i as u32, resource: wgpu::BindingResource::TextureView(t) }),
            );
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("orbiters blur"), layout, entries: &entries }) // i18n: not shown (names a graphics debugger shows)
        };
        let mut passes = Vec::with_capacity(2 * LEVELS);
        for k in 0..LEVELS {
            let source = if k == 0 { &content } else { &levels[k - 1] };
            let scratch = &across[k];
            passes.push(group(&res.blur_layout, &self.uniforms[2 * k], &[source]));
            passes.push(group(&res.blur_layout, &self.uniforms[2 * k + 1], &[scratch]));
        }
        let composite = group(&res.composite_layout, &self.uniforms[2 * LEVELS], &[&content, &levels[0], &levels[1]]);
        self.targets = Some(Targets { content, content_size, across, levels, level_sizes, passes, composite });
    }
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
    textures: Vec<(TextureId, wgpu::Texture, TextureOptions)>,
    /// Offscreen size in pixels: the band and the margin below it.
    size: [u32; 2],
    band_px: f32,
    ppp: f32,
    look: Look,
    /// What the copies and the look sum up to ([`Fingerprint`]).
    fingerprint: u64,
    /// Pre-tessellation shape fingerprint when all shapes in the band were hashable.
    shape_fingerprint: Option<u64>,
    /// True when pre-tessellation fingerprint matched the cached band: skip tessellation, mirror, and blur passes.
    cached: bool,
    /// The pass it was made in.
    pass: u64,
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
        let Some(res) = resources.get_mut::<BlurResources>() else { return Vec::new() };
        forget_old(res, self.pass);
        if self.cached {
            if let Some(band) = res.bands.get_mut(&self.id) {
                if band.shows_shape == self.shape_fingerprint && band.requested_size == self.size && band.targets.is_some() {
                    band.pass = self.pass;
                    return Vec::new();
                }
            }
            return Vec::new();
        }
        let mut band = res.bands.remove(&self.id).or_else(|| res.spare.take()).unwrap_or_else(|| Band::new(device));
        band.pass = self.pass;
        band.requested_size = self.size;
        // A band wider or taller than a texture can be (a window across several monitors) is blurred at a lower
        // density instead of failing validation.
        let limit = device.limits().max_texture_dimension_2d.max(1) as f32;
        let k = (limit / self.size[0].max(1) as f32).min(limit / self.size[1].max(1) as f32).min(1.0);
        let size = self.size.map(|v| ((v as f32 * k).floor() as u32).max(1));
        let (ppp, band_px) = (self.ppp * k, (self.band_px * k).round());
        let half_res = self.look.blur >= 4.0;
        let textures_changed = band.mirror(device, &self.textures);
        band.resize(device, res, size, half_res);
        if !textures_changed && band.shows == Some(self.fingerprint) && band.targets.is_some() {
            // Nothing under the band changed: last frame's blur is still right.
            band.shows_shape = self.shape_fingerprint;
            res.bands.insert(self.id, band);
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
        let content_scale = if half_res { 0.5 } else { 1.0 };
        let content_size = band.targets.as_ref().map_or(size, |t| t.content_size);
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: content_size, pixels_per_point: ppp * content_scale };
        let commands = band.renderer.update_buffers(device, queue, encoder, &primitives, &screen);
        let strongest = self.look.blur * ppp;
        let [w, h] = size.map(|v| v as f32);
        let uniform_key = (size, half_res, band_px.to_bits(), ppp.to_bits(), [self.look.blur, self.look.solid, self.look.darken, self.look.fade].map(f32::to_bits));
        let uniforms = |dim: [f32; 2], pass: [f32; 4]| Uniforms {
            size: [dim[0], dim[1], band_px, (self.look.solid * ppp).round()],
            look: [strongest, self.look.darken, self.look.fade, if res.linear_target { 1.0 } else { 0.0 }],
            pass,
        };
        if let Some(t) = &band.targets {
            if band.last_uniform_key != Some(uniform_key) {
                for (k, step) in level_steps().into_iter().enumerate() {
                    let dim = t.level_sizes[k].map(|v| v as f32);
                    let scale = [dim[0] / w.max(1.0), dim[1] / h.max(1.0)];
                    for direction in 0..2 {
                        queue.write_buffer(&band.uniforms[2 * k + direction], 0, bytemuck::bytes_of(&uniforms(dim, [direction as f32, step * strongest * scale[direction], 0.0, 0.0])));
                    }
                }
                let uv_scale = [
                    (w * content_scale) / (t.content_size[0].max(1) as f32),
                    (band_px * content_scale) / (t.content_size[1].max(1) as f32),
                ];
                queue.write_buffer(&band.uniforms[2 * LEVELS], 0, bytemuck::bytes_of(&uniforms(uv_scale, [0.0; 4])));
                band.last_uniform_key = Some(uniform_key);
            }
            band.renderer.render(&mut begin(encoder, &t.content), &primitives, &screen);
            // Each level from the one before: across into its scale's scratch texture, then down into the level.
            for k in 0..LEVELS {
                let scratch = &t.across[k];
                for (pass, target) in [(2 * k, scratch), (2 * k + 1, &t.levels[k])] {
                    let mut p = begin(encoder, target);
                    p.set_pipeline(&res.blur);
                    p.set_bind_group(0, &t.passes[pass], &[]);
                    p.draw(0..3, 0..1);
                }
            }
            band.shows = Some(self.fingerprint);
            band.shows_shape = self.shape_fingerprint;
        }
        res.bands.insert(self.id, band);
        commands
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let Some(res) = resources.get::<BlurResources>() else { return };
        let Some(t) = res.bands.get(&self.id).and_then(|b| b.targets.as_ref()) else { return };
        pass.set_pipeline(&res.composite);
        pass.set_bind_group(0, &t.composite, &[]);
        pass.draw(0..3, 0..1);
    }
}
