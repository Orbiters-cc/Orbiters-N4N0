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

use crate::tries::{self, Tries};
use crate::backdrop::{self, Backdrop, BackdropCallback, BackdropResources, Composite, Look, StandIn, Under};
use crate::blur::Textures;
use crate::looks::{self, Corners, Fill};
use crate::surface::{self, Behind};
use crate::{look, paint, theme, widgets};
use egui::layers::ShapeIdx;
use egui::{pos2, vec2, Color32, Context, Id, LayerId, Painter, Pos2, Rect, Shape, TextureId};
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

    /// What is behind shines through, blurred: neither bent nor lit ([`Fill::Translucent`]); the page around it is as it is.
    pub const TRANSLUCENT: Material = Material { refraction: 0.0, outer: 0.0, dispersion: 0.0, clear: 1.0, rim: 0.0, glow: 0.0, page_blur: 0.0, page_dim: PLAIN_DIM, ..Material::PANEL };

    /// The luminance (WCAG) nothing in the body exceeds.
    fn ceiling(&self) -> f32 {
        look::luminance(Color32::from_gray(self.brightest))
    }

    /// The brightest a body of it can be (with the step its grain adds).
    #[cfg(test)]
    fn most(&self) -> Color32 {
        Color32::from_gray(self.brightest.saturating_add(1))
    }

    /// The shader's `held(face(x))`: what `x` behind a body of it looks like.
    pub(crate) fn toned(&self, x: [f32; 3]) -> [f32; 3] {
        let part = |c: Color32| [c.r(), c.g(), c.b()].map(|x| f32::from(x) / 255.0);
        let l = 0.299 * x[0] + 0.587 * x[1] + 0.114 * x[2];
        let range = (self.high - self.low).max(0.001);
        let t = if self.slope < range {
            self.low + self.slope * l + (range - self.slope) * l * l
        } else {
            let r = self.slope / range;
            self.low + self.slope * l / (1.0 + (r * r * r - 1.0) * l * l * l).powf(1.0 / 3.0)
        };
        let kept = self.saturation * (1.0 + ((t / l.max(0.02)).min(1.5) - 1.0) * 0.7);
        let own = part(theme::surface_strong());
        let face: [f32; 3] = std::array::from_fn(|c| {
            let through = (t + (x[c] - l) * kept).clamp(0.0, 1.0);
            through + (own[c] * (0.86 + 0.26 * l) + 0.05 * l - through) * self.tint
        });
        let color = Color32::from_rgb((face[0] * 255.0) as u8, (face[1] * 255.0) as u8, (face[2] * 255.0) as u8);
        let share = (self.ceiling() / look::luminance(color).max(1e-5)).min(1.0);
        // (In light, not in the bytes: nearly the curve's own power.)
        face.map(|x| x * share.powf(1.0 / 2.2))
    }

    /// The ground the words' colours are chosen on: that, under the faint white of a cell in it.
    pub(crate) fn ground(&self) -> Color32 {
        look::over(theme::white(CELL), Color32::from_gray(self.brightest.saturating_add(1)))
    }

    /// Points from the outline within which the edge is drawn; further in, the body is flat.
    fn reach(&self) -> f32 {
        self.depth.max(self.outer_depth).max(GLOW_REACH)
    }
}

/// What the person made of the glass (Settings, Appearance), each beside what it is by itself (1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    /// How blurred what is behind is.
    pub blur: f32,
    /// How far the edge bends it.
    pub bend: f32,
    /// The light on the edge.
    pub light: f32,
    /// How much of the surface's own colour is in it.
    pub tint: f32,
    /// How strongly the colours behind come through.
    pub colour: f32,
}

impl Tuning {
    pub const USUAL: Tuning = Tuning { blur: 1.0, bend: 1.0, light: 1.0, tint: 1.0, colour: 1.0 };

    /// `m` so. What words are read on stays as bright as it may be, whatever is chosen.
    fn on(&self, m: Material) -> Material {
        let bent = self.bend.max(0.0);
        Material {
            refraction: m.refraction * bent,
            outer: m.outer * bent,
            dispersion: m.dispersion * bent.min(1.5),
            blur: m.blur * self.blur.max(0.1),
            rim: (m.rim * self.light.max(0.0)).min(1.0),
            glow: m.glow * self.light.max(0.0),
            // (Twice as much of it is most of it.)
            tint: if self.tint <= 1.0 { m.tint * self.tint.max(0.0) } else { m.tint + (0.7 - m.tint) * (self.tint - 1.0).min(1.0) },
            saturation: m.saturation * self.colour.max(0.0),
            ..m
        }
    }
}

static TUNING: RwLock<Tuning> = RwLock::new(Tuning::USUAL);

/// Glass is like this from now on (the window's, each frame).
pub fn tune(t: Tuning) {
    if tuning() != t {
        *TUNING.write().unwrap_or_else(|e| e.into_inner()) = t;
    }
}

pub fn tuning() -> Tuning {
    #[cfg(test)]
    if let Some(t) = OF_A_TEST.get() {
        return t;
    }
    *TUNING.read().unwrap_or_else(|e| e.into_inner())
}

/// What glass is made of now.
pub(crate) fn material() -> Material {
    studied().material.unwrap_or_else(|| tuning().on(Material::PANEL))
}

/// What a surface of `fill` over a page is made of now.
fn material_of(fill: Fill) -> Material {
    if fill == Fill::Glass {
        return material();
    }
    let (m, t) = (material(), Material::TRANSLUCENT);
    Material { refraction: t.refraction, outer: t.outer, dispersion: t.dispersion, clear: t.clear, rim: t.rim, glow: t.glow, page_blur: t.page_blur, page_dim: t.page_dim, ..m }
}

#[cfg(test)]
thread_local! {
    /// What a test tunes on its thread alone.
    pub(crate) static OF_A_TEST: std::cell::Cell<Option<Tuning>> = const { std::cell::Cell::new(None) };
}

/// What a surface on a page is made of where the desktop is behind the window ([`crate::see_through`]), which nobody can read: its own
/// colour, over the page's ground. That is lighter than a dark desktop and darker than a white one, and it takes the
/// strength out of a busy one; as much of it as the words on it need over white ([`Material::brightest`]).
pub(crate) fn veil() -> Option<Color32> {
    let ground = crate::see_through::now()?;
    let own = theme::surface_strong();
    let light = |c: Color32| f32::from(c.r().max(c.g()).max(c.b()));
    let (page, own_light, most) = (light(ground.brightest()), light(own), f32::from(material().brightest));
    let least = if page > most { (page - most) / (page - own_light).max(1.0) } else { 0.0 };
    Some(theme::alpha(own, least.clamp(VEIL, 1.0)))
}

/// The least of its colour such a surface has: less is no surface over a dark desktop.
const VEIL: f32 = 0.42;

/// What a panel over the page is there: the theme's dark where the page has nothing, and how much of the desktop it hides. It is laid in the place
/// of the page and not over it, so the desktop is seen through it once, and less than beside it: half way between what
/// its words need over white and nothing of it.
fn of_the_desktop() -> Option<(Color32, f32)> {
    let ground = crate::see_through::now()?;
    let least = 1.0 - f32::from(material().brightest) / 255.0;
    Some((ground.color, ground.opacity.max(least + (1.0 - least) * 0.4)))
}

/// How white a cell with words in it may be on glass, for its fainter words to pass there.
pub const CELL: f32 = 0.035;

/// How far inside the outline its light reaches, in points.
pub(crate) const GLOW_REACH: f32 = 34.0;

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

pub(crate) fn studied() -> Study {
    STUDY.read().map(|s| *s).unwrap_or_default()
}

/// [`GROUND_EVERY`], for [`crate::backdrop`].
pub(crate) fn ground_every() -> Duration {
    if studied().hold { Duration::MAX } else { GROUND_EVERY }
}

/// A frame as it was drawn in this pass, to draw more of the same over what lies in it.
#[derive(Clone)]
pub enum Pane {
    /// One colour; `lined`: its outline is drawn already.
    Plain { fill: Color32, lined: bool },
    /// Of the page behind it, copied for it alone.
    Glass(Arc<Lit>),
    /// Of the window's background ([`surface::pane`]).
    /// `owed`: its edge's line is not drawn yet ([`surface::pane_at`]; its corners' radius).
    Behind { behind: Behind, glass: bool, material: Material, owed: Option<f32> },
}

impl Default for Pane {
    fn default() -> Self {
        Pane::Plain { fill: theme::surface_strong(), lined: false }
    }
}

/// One panel of glass in this pass.
pub struct Lit {
    id: Id,
    area: Rect,
    body: Body,
    inside: Rect,
    material: Material,
    /// It has a rim of its own.
    rim: bool,
    parts: AtomicUsize,
}

/// Its outline, in pixels of the area.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Body {
    rect: Rect,
    radius: f32,
    corners: Corners,
    ppp: f32,
    /// How much of the lens there is (a panel that is still small has a thinner edge).
    lens: f32,
}

/// What the plain panel dims the page by, and its shadow.
pub const PLAIN_DIM: f32 = 0.55;

/// The page behind a window that opens over it, in this pass: what [`Page::panel`] draws the window's surface on.
pub struct Page {
    id: Id,
    /// Of glass, or translucent: where the page around the window goes, once it is known.
    of: Option<(Material, Rect)>,
    fill: Fill,
    /// How much of it is glass by now, over the plain surface.
    comes: f32,
}

/// The page in `area` behind a window that opens over it, `shown` how far that is (0 to 1): darkened by `usual`, or, where
/// frames are of glass, blurred a little and darkened. `id` keep it stable; `painter` paints on the window's own layer, over
/// all it lies on. Then its shadow, if it has one, then [`Page::panel`].
pub fn page(painter: &Painter, id: Id, area: Rect, usual: Color32, shown: f32) -> Page {
    let ctx = painter.ctx();
    let study = studied();
    let fill = looks::now().frames;
    let ppp = ctx.pixels_per_point();
    let snap = |p: Pos2| pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp);
    let area = Rect::from_min_max(snap(area.min), snap(area.max));
    let shown = shown.clamp(0.0, 1.0);
    let textures = if matches!(fill, Fill::Glass | Fill::Translucent) && area.is_positive() { surface::textures(ctx) } else { None };
    let Some((textures, comes)) = textures.and_then(|t| is_glass(ctx, id, &t, area, &study).map(|k| (t, k))) else {
        painter.rect_filled(area, 0.0, usual);
        return Page { id, of: None, fill, comes: 0.0 };
    };
    let of = Page::behind(painter, id, textures, area, fill, shown * comes, true);
    if comes < 1.0 {
        painter.rect_filled(area, 0.0, usual.gamma_multiply(1.0 - comes));
    }
    Page { id, of: Some(of), fill, comes }
}

/// A frame of a page over what else lies on it (the blocks beside a flow, over the flow): [`surface::pane`] where the page itself is
/// behind it. `id` keep it stable.
pub fn pane_over(painter: &Painter, id: Id, rect: Rect, radius: f32, usual: Color32) -> Pane {
    let ctx = painter.ctx();
    let fill = looks::now().frames;
    let area = ctx.content_rect();
    let textures = if matches!(fill, Fill::Glass | Fill::Translucent) { surface::textures(ctx) } else { None };
    let of = textures.and_then(|t| is_glass(ctx, id, &t, area, &studied()).map(|k| (t, k)));
    let comes = of.as_ref().map_or(0.0, |of| of.1);
    let of = of.map(|(t, _)| Page::behind(painter, id, t, area, fill, 0.0, false));
    Page { id, of, fill, comes }.panel(painter, rect, radius, usual, 1.0)
}

/// How far around a menu what is behind it is copied: as far as its blur reaches; in steps, so that one that grows keeps its copy.
const AROUND: f32 = 48.0;
const STEP: f32 = 64.0;

/// The surface of what opens beside its control (a menu, a list, a popover) in a layer over the page: of what elements are made of,
/// over what lies under it. None where it is the plain one ([`widgets::panel`]).
pub(crate) fn popover(painter: &Painter, rect: Rect, radius: f32) -> Option<Pane> {
    let (ctx, layer, fill) = (painter.ctx(), painter.layer_id(), looks::now().elements);
    if layer == LayerId::background() || !matches!(fill, Fill::Glass | Fill::Translucent) || !rect.is_positive() {
        return None;
    }
    let textures = surface::textures(ctx)?;
    let pass = ctx.cumulative_pass_nr();
    let nth = with(ctx, |all| {
        if all.popovers.0 != pass {
            all.popovers = (pass, Vec::new());
        }
        let n = all.popovers.1.iter().filter(|l| **l == layer).count();
        all.popovers.1.push(layer);
        n
    });
    let around = rect.expand(AROUND);
    let area = Rect::from_min_max(pos2((around.left() / STEP).floor() * STEP, (around.top() / STEP).floor() * STEP), pos2((around.right() / STEP).ceil() * STEP, (around.bottom() / STEP).ceil() * STEP)).intersect(ctx.content_rect());
    let id = layer.id.with(("orbiters-popover", nth));
    if !area.is_positive() {
        return None;
    }
    let comes = is_glass(ctx, id, &textures, area, &studied())?;
    let of = Page::behind(painter, id, textures, area, fill, 0.0, false);
    let of = (Material { brightest: of.0.brightest.min(MENU), ..of.0 }, of.1);
    paint::shadow(painter, rect, radius, vec2(0.0, 12.0), 30.0, -8.0, theme::black(0.35));
    let pane = Page { id, of: Some(of), fill, comes }.panel(painter, rect, radius, theme::surface_strong(), 1.0);
    pane.outline(painter, rect, theme::squircle(radius));
    Some(pane)
}

/// The brightest of a menu: words are read on it in their usual colours, so that all that opens one needs to know nothing of it.
pub(crate) const MENU: u8 = 0x24;

impl Page {
    fn behind(painter: &Painter, id: Id, textures: Textures, area: Rect, fill: Fill, shown: f32, dims: bool) -> (Material, Rect) {
        let material = material_of(fill);
        let placeholder = painter.add(Shape::Noop);
        let layer = painter.layer_id();
        let (blur, dim) = if dims { (material.page_blur, material.page_dim) } else { (0.0, 0.0) };
        // (Where the desktop shows through the window, the copy says so.)
        let base = crate::see_through::base();
        let page = Look { strength: shown, blur, dim, focus: Rect::NOTHING, radius: 0.0, reach: 1.0, far: 1.0, base };
        with(painter.ctx(), |all| {
            all.stand_ins.push(StandIn { layer, at: placeholder.0, shape: Shape::rect_filled(area, 0.0, theme::black(dim * shown)) });
            all.wanted.push(Wanted { id, layer, placeholder, clip: painter.clip_rect(), textures, area, page, hole: Rect::NOTHING });
        });
        (material, area)
    }

    pub fn is_glass(&self) -> bool {
        self.of.is_some()
    }

    /// The window's surface over `rect`, `radius` as for a quarter circle, `alpha` of it: `usual` is its colour where frames are
    /// drawn as ever. What is drawn in it is drawn in [`Pane::tokens`].
    pub fn panel(self, painter: &Painter, rect: Rect, radius: f32, usual: Color32, alpha: f32) -> Pane {
        let ctx = painter.ctx();
        let alpha = alpha.clamp(0.0, 1.0);
        let Some((material, area)) = self.of.filter(|_| rect.is_positive()) else {
            let fill = if self.fill == Fill::Transparent { usual } else { surface::opaque(usual) };
            let retro = crate::retro::on();
            if retro {
                crate::retro::window(painter, rect, radius, fill.gamma_multiply(alpha));
            } else {
                widgets::frame(painter, rect, radius, fill.gamma_multiply(alpha));
            }
            surface::note_frame(painter, rect);
            return Pane::Plain { fill, lined: retro };
        };
        if self.comes < 1.0 {
            widgets::frame(painter, rect, radius, surface::opaque(usual).gamma_multiply(alpha));
        }
        let alpha = alpha * self.comes;
        let ppp = ctx.pixels_per_point();
        let study = studied();
        let body = Body::of(rect, area, radius, ppp, &material);
        let inside = inside(&body, &material);
        let hole = if alpha >= 1.0 && painter.opacity() >= 1.0 { inside } else { Rect::NOTHING };
        let layer = painter.layer_id();
        with(ctx, |all| {
            if let Some(w) = all.wanted.iter_mut().rev().find(|w| w.id == self.id) {
                (w.page.focus, w.page.radius, w.hole) = (rect, radius, hole);
            }
        });
        let lit = Arc::new(Lit { id: self.id, area, body, inside, material, rim: material.rim > 0.0, parts: AtomicUsize::new(0) });
        if let Some(at) = lit.add(painter, Part::Body { hollow: study.hollow }, alpha * painter.opacity()) {
            // (Seen through another panel over it, it is a surface about as bright.)
            let like = theme::alpha(theme::surface_strong(), 0.9 * alpha * painter.opacity());
            let shape = Shape::mesh(paint::squircle_mesh(rect, theme::squircle(radius), like, 1.0 / ppp));
            with(ctx, |all| all.stand_ins.push(StandIn { layer, at: at.0, shape }));
        }
        surface::note_frame(painter, rect);
        Pane::Glass(lit)
    }
}

impl Page {
    /// [`widgets::panel`] as the window's surface, `alpha` of it.
    pub fn window(self, painter: &Painter, rect: Rect, radius: f32) -> Pane {
        if !self.is_glass() {
            widgets::panel(painter, rect, radius);
            surface::note_frame(painter, rect);
            return Pane::Plain { fill: theme::surface_strong(), lined: true };
        }
        paint::shadow(painter, rect, radius, vec2(0.0, 24.0), 60.0, -10.0, theme::black(0.6));
        let pane = self.panel(painter, rect, radius, theme::surface_strong(), 1.0);
        pane.outline(painter, rect, theme::squircle(radius));
        pane
    }
}

/// A window over the page in one go: the page around it in `area`, the panel's shadow, the panel. `open` is how far it has
/// opened, 0 to 1 (a spring may go a little past): it comes out of what was pressed and goes back into it.
pub fn panel(painter: &Painter, id: Id, area: Rect, rect: Rect, radius: f32, open: f32) -> Pane {
    let shown = open.clamp(0.0, 1.0);
    let page = page(painter, id, area, theme::black(PLAIN_DIM * shown), open);
    let glass = page.is_glass();
    paint::shadow(painter, rect, radius, vec2(0.0, 24.0), 60.0, -10.0, theme::black(if glass { 0.6 } else { 0.55 } * shown));
    let pane = page.panel(painter, rect, radius, theme::surface_strong(), if glass { shown / 0.12 } else { 1.0 });
    pane.outline(painter, rect, theme::squircle(radius));
    pane
}

/// Keeps `pane` for what is drawn in its layer in this pass, which may lay some of it over what scrolls ([`of_layer`]).
pub(crate) fn keep(painter: &Painter, pane: Pane) {
    let key = Id::unique(("orbiters-glass-of", painter.layer_id().id));
    painter.ctx().data_mut(|d| d.insert_temp(key, pane));
}

/// The window that `painter`'s layer is of ([`crate::dialog`]).
pub fn of_layer(painter: &Painter) -> Pane {
    let key = Id::unique(("orbiters-glass-of", painter.layer_id().id));
    painter.ctx().data(|d| d.get_temp::<Pane>(key)).unwrap_or_default()
}

impl Pane {
    /// The page shines through it.
    pub fn is_glass(&self) -> bool {
        !matches!(self, Pane::Plain { .. })
    }

    /// The colours to draw the frame's words with: those that pass on its brightest ground.
    pub fn tokens(&self) -> look::Tokens {
        match self {
            Pane::Plain { .. } => theme::tokens(),
            Pane::Glass(lit) => words_on(lit.material.ground()),
            Pane::Behind { material, .. } => words_on(material.ground()),
        }
    }

    /// What a row in the frame is filled with: nothing of its own but where it is `lit` (0 to 1: under the pointer, open).
    pub fn row(&self, lit: f32) -> Color32 {
        match self {
            Pane::Plain { fill, .. } => theme::mix(*fill, theme::ink_800(), lit),
            _ => theme::white(0.075 * lit.clamp(0.0, 1.0)),
        }
    }

    /// `fill` where it hides what is behind it, else nothing: what a picture on the frame fades into.
    pub fn hiding(&self, fill: Color32) -> Color32 {
        if self.is_glass() { Color32::TRANSPARENT } else { fill }
    }

    /// `fill`, or the nearest to it on a frame that has no one colour: the ring that parts a dot from the picture it lies on.
    pub fn ring(&self, fill: Color32) -> Color32 {
        if self.is_glass() { theme::ink_750() } else { fill }
    }

    /// The frame's own material over what scrolls in `rect`: none of it at the height `from`, all of it at `to`, times
    /// `strength`. Its outline is the frame's. Of one colour, that is it, cut to `points`.
    pub fn fade(&self, painter: &Painter, rect: Rect, from: f32, to: f32, strength: f32, points: &[Pos2]) {
        let strength = strength.clamp(0.0, 1.0);
        if strength <= 0.0 || !rect.is_positive() {
            return;
        }
        let ink = match self {
            Pane::Glass(lit) if lit.add(painter, Part::Band { rect, from, to }, strength * painter.opacity()).is_some() => return,
            Pane::Behind { behind, .. } => {
                painter.add(behind.fade(points, |y| strength * ((y - from) / (to - from)).clamp(0.0, 1.0)));
                return;
            }
            Pane::Plain { fill, .. } => *fill,
            Pane::Glass(_) => theme::surface_strong(),
        };
        paint::fill_convex(painter, points, |at| theme::alpha(ink, strength * ((at.y - from) / (to - from)).clamp(0.0, 1.0)));
    }

    /// A disc of the frame's material (what separates a round picture from what it lies on).
    pub fn disc(&self, painter: &Painter, centre: Pos2, radius: f32) {
        let ink = match self {
            Pane::Glass(lit) if lit.add(painter, Part::Disc { centre, radius }, painter.opacity()).is_some() => return,
            Pane::Behind { behind, .. } => {
                let points: Vec<Pos2> = (0..32).map(|i| centre + egui::Vec2::angled(std::f32::consts::TAU * i as f32 / 32.0) * radius).collect();
                painter.add(behind.fade(&points, |_| 1.0));
                return;
            }
            Pane::Plain { fill, .. } => *fill,
            Pane::Glass(_) => theme::surface_strong(),
        };
        if crate::retro::on() && !crate::retro::cuts_round() {
            let points: Vec<Pos2> = (0..48).map(|i| centre + egui::Vec2::angled(std::f32::consts::TAU * i as f32 / 48.0) * radius).collect();
            paint::fill_convex(painter, &points, |_| ink);
            return;
        }
        painter.circle_filled(centre, radius, ink);
    }

    /// The line along the outline of a frame that has none yet, over what lies in it (`radius` as [`paint::stroke_squircle`]'s).
    pub fn outline(&self, painter: &Painter, rect: Rect, radius: f32) {
        if let Pane::Behind { behind, glass: true, owed: Some(corner), .. } = self {
            painter.add(surface::edge(rect, *corner, behind, painter.ctx().pixels_per_point()));
            return;
        }
        let rim = match self {
            Pane::Plain { lined, .. } => *lined,
            Pane::Glass(lit) => lit.rim,
            Pane::Behind { glass, .. } => *glass,
        };
        if !rim {
            paint::stroke_squircle(painter, rect, radius, theme::hairline());
        }
    }
}

/// The colours of words on a ground as bright as `ground`.
pub(crate) fn words_on(ground: Color32) -> look::Tokens {
    let own = theme::tokens();
    let mut t = own.over(ground);
    // (The faintest step carries no words: it keeps its distance from the step above it.)
    let lift = look::luminance(t.fg_3) / look::luminance(own.fg_3).max(1e-3);
    if lift > 1.0 {
        t.fg_4 = theme::mix(own.fg_4, t.fg_3, ((lift - 1.0) * 0.35).min(0.5));
    }
    t
}

enum Part {
    Body { hollow: bool },
    Band { rect: Rect, from: f32, to: f32 },
    Disc { centre: Pos2, radius: f32 },
}

impl Lit {
    /// Its shape; none when there is no room for another part.
    fn add(&self, painter: &Painter, part: Part, alpha: f32) -> Option<ShapeIdx> {
        let slot = self.parts.fetch_add(1, Ordering::Relaxed);
        if slot >= PARTS {
            return None;
        }
        let ppp = self.body.ppp;
        let px = |p: Pos2| (p - self.area.min) * ppp;
        let corners = |r: Rect| { let (a, b) = (px(r.min), px(r.max)); [a.x, a.y, b.x, b.y] };
        let mut uniforms = Uniforms::of(&self.body, &self.material, self.area, self.inside, alpha);
        let what = match part {
            Part::Body { hollow } => if hollow { What::Hollow } else { What::Body },
            Part::Band { rect, from, to } => {
                uniforms.part = corners(rect);
                (uniforms.ramp[0], uniforms.ramp[1]) = ((from - self.area.top()) * ppp, (to - self.area.top()) * ppp);
                What::Part
            }
            Part::Disc { centre, radius } => {
                let r = Rect::from_center_size(centre, egui::Vec2::splat(2.0 * radius));
                uniforms.part = corners(r.expand(1.0 / ppp));
                uniforms.ramp[2] = radius * ppp;
                What::Part
            }
        };
        Some(painter.add(egui_wgpu::Callback::new_paint_callback(self.area, GlassCallback { id: self.id, slot, uniforms, what })))
    }
}

impl Body {
    /// `radius` as for a quarter circle.
    fn of(rect: Rect, area: Rect, radius: f32, ppp: f32, material: &Material) -> Self {
        let r = rect.translate(-area.min.to_vec2());
        let half = rect.size().min_elem() * 0.5;
        let corners = looks::corners();
        let radius = match corners {
            Corners::Squircle => theme::squircle(radius).min(half),
            c => looks::reach(c, radius, half),
        };
        Self { corners, rect: Rect::from_min_max((r.min.to_vec2() * ppp).to_pos2(), (r.max.to_vec2() * ppp).to_pos2()), radius: radius * ppp, ppp, lens: (half / (material.reach() * 1.6)).clamp(0.05, 1.0) }
    }

    /// The signed distance to the outline (as the shader's `outline`).
    #[cfg(test)]
    fn distance(&self, p: Pos2) -> f32 {
        let half = self.rect.size() * 0.5;
        let r = self.radius.min(half.min_elem()).max(0.001);
        let q = (p - self.rect.center()).abs() - (half - egui::Vec2::splat(r));
        let sides = (q.x - r).max(q.y - r);
        match self.corners {
            Corners::Squircle => {}
            Corners::Rounded if q.x > 0.0 && q.y > 0.0 => return q.length() - r,
            Corners::Bevel => return sides.max((q.x + q.y - r) * std::f32::consts::FRAC_1_SQRT_2),
            Corners::Rabbet if q.x > 0.0 && q.y > 0.0 => return q.x.min(q.y),
            Corners::Rabbet if q.x <= 0.0 && q.y <= 0.0 => return sides.max(-q.length()),
            Corners::Rabbet => return sides.max(if q.x > 0.0 { q.y } else { q.x }),
            Corners::Rounded | Corners::Sharp => return sides,
        }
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

#[cfg(test)]
pub(crate) fn distance_of(rect: Rect, area: Rect, radius: f32, p: Pos2) -> f32 {
    Body::of(rect, area, radius, 1.0, &Material::PANEL).distance(p)
}

/// The part of the body where it is flat, in whole pixels of the area: nothing of the edge reaches it, corners included.
/// Empty when the panel is too small to have one.
fn inside(body: &Body, material: &Material) -> Rect {
    let reach = material.reach() * body.ppp;
    let half = body.rect.size().min_elem() * 0.5;
    let radius = body.radius.min(half);
    // How far inside its box the outline lies on the diagonal, on each axis, as a share of the radius.
    let share = match body.corners {
        Corners::Squircle => 1.0 - 0.5f32.powf(0.25),
        Corners::Rounded => 1.0 - std::f32::consts::FRAC_1_SQRT_2,
        Corners::Bevel => 0.5,
        Corners::Rabbet => 1.0,
        Corners::Sharp => 0.0,
    };
    let corner = radius * share + reach * std::f32::consts::FRAC_1_SQRT_2;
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

/// What a panel that is open is made of.
#[derive(Clone, Copy, PartialEq)]
enum Is {
    Plain,
    /// Plain until the glass is there.
    Waits,
    /// Of glass since that time, over the plain surface it was.
    Comes(f64),
    Glass,
}

/// How long that takes, in seconds.
const COMES: f64 = 0.25;

/// A panel that is open: whether it is glass, and what gives its textures back.
struct Open {
    id: Id,
    is: Is,
    textures: Textures,
    pass: u64,
}

#[derive(Default)]
struct All {
    wanted: Vec<Wanted>,
    open: Vec<Open>,
    /// What is seen of the panels of this pass through others over them.
    stand_ins: Vec<StandIn>,
    /// The layers a [`popover`] was drawn in, in which pass.
    popovers: (u64, Vec<LayerId>),
}

fn with<R>(ctx: &Context, f: impl FnOnce(&mut All) -> R) -> R {
    let all = ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<All>>>(Id::unique("orbiters-glass")).clone());
    let mut all = all.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f(&mut all)
}

/// How much glass the panel `id` is, None while it is the plain one: decided in its first pass, and kept while it is open. One that
/// opened before the glass was there (the first window after a start) comes to it from the plain surface once it is.
fn is_glass(ctx: &Context, id: Id, textures: &Textures, area: Rect, study: &Study) -> Option<f32> {
    let (pass, now) = (ctx.cumulative_pass_nr(), ctx.input(|i| i.time));
    let known = with(ctx, |all| {
        all.open.iter_mut().find(|o| o.id == id).map(|o| {
            o.pass = pass;
            o.is
        })
    });
    let is = match known {
        // (What the page is copied with was refused meanwhile.)
        Some(Is::Glass | Is::Comes(_)) if !backdrop::there(textures) => Is::Waits,
        Some(is @ (Is::Plain | Is::Glass)) => is,
        Some(Is::Comes(since)) if now - since >= COMES => Is::Glass,
        Some(is @ Is::Comes(_)) => is,
        None | Some(Is::Waits) => {
            if study.solid || crate::is_optimized() || !hooked(ctx) {
                Is::Plain
            } else if !ready(ctx, textures) {
                Is::Waits
            } else if !study.always && slow(textures, backdrop::copied(area, ctx.pixels_per_point(), backdrop::DENSITY).0) {
                Is::Plain
            } else if known.is_some() {
                Is::Comes(now)
            } else {
                Is::Glass
            }
        }
    };
    with(ctx, |all| match all.open.iter_mut().find(|o| o.id == id) {
        Some(o) => o.is = is,
        None => all.open.push(Open { id, is, textures: textures.clone(), pass }),
    });
    match is {
        Is::Plain | Is::Waits => None,
        Is::Glass => Some(1.0),
        Is::Comes(since) => {
            ctx.request_repaint();
            // (Its first frame is not nothing: its copy is made in it.)
            Some(crate::anim::ease::in_out(((now - since) / COMES) as f32).clamp(0.02, 1.0))
        }
    }
}

/// Whether there is glass to be had now; it is asked for otherwise.
pub(crate) fn can(ctx: &Context, textures: &Textures) -> bool {
    hooked(ctx) && ready(ctx, textures)
}

/// Whether a copy of `w` by `h` pixels and its blurs would take this GPU too long, by what the last ones took.
pub(crate) fn slow(textures: &Textures, [w, h]: [u32; 2]) -> bool {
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

/// The layers under `layer`, back to front, whole, then what is in it before the shape `at`.
fn below(ctx: &Context, layer: LayerId, at: ShapeIdx) -> Vec<(LayerId, std::ops::Range<usize>)> {
    let page = LayerId::background();
    let mut all = Vec::new();
    if layer != page {
        all.push((page, 0..usize::MAX));
        ctx.memory(|m| all.extend(m.layer_ids().take_while(|l| *l != layer).filter(|l| *l != page).map(|l| (l, 0..usize::MAX))));
    }
    all.push((layer, 0..at.0));
    all
}

fn finish(ctx: &Context) {
    let pass = ctx.cumulative_pass_nr();
    surface::finish(ctx);
    // (So that the first window that opens finds the glass there.)
    let shines = |f: Fill| matches!(f, Fill::Glass | Fill::Translucent);
    let looks = looks::now();
    if (shines(looks.elements) || shines(looks.frames)) && !crate::is_optimized() {
        if let Some(textures) = surface::textures(ctx) {
            ahead(ctx, &textures);
        }
    }
    let (wanted, stand_ins, closed) = with(ctx, |all| {
        let closed: Vec<Open> = all.open.extract_if(.., |o| o.pass != pass).collect();
        (std::mem::take(&mut all.wanted), std::mem::take(&mut all.stand_ins), closed)
    });
    for o in closed.into_iter().filter(|o| matches!(o.is, Is::Comes(_) | Is::Glass)) {
        backdrop::release(&o.textures, o.id);
    }
    let ppp = ctx.pixels_per_point();
    for w in wanted {
        let (size, low) = backdrop::copied(w.area, ppp, backdrop::DENSITY);
        let layers = below(ctx, w.layer, w.placeholder);
        let content = Under { layers: &layers, area: w.area, low, size, base: w.page.base, waits: true, stand_ins: &stand_ins }.gather_anyway(ctx, &w.textures, w.id);
        let full = [(w.area.width() * ppp).round(), (w.area.height() * ppp).round()];
        let hole = if w.hole.is_positive() { [w.hole.min.x, w.hole.min.y, w.hole.max.x, w.hole.max.y] } else { [0.0; 4] };
        let composite = Composite::of(&w.page, w.area, ppp, full).around(hole);
        let callback = BackdropCallback { id: w.id, content, area: w.area, size, composite, pass, now: ctx.input(|i| i.time), ground: true, every: ground_every(), around: true };
        ctx.graphics_mut(|g| g.entry(w.layer).set(w.placeholder, w.clip, egui_wgpu::Callback::new_paint_callback(w.area, callback).into()));
    }
}

/// The pipelines, made on a thread of their own the first time they are asked for: a window that opens meanwhile is plain until
/// they are there ([`Is::Waits`]).
struct GlassResources {
    format: wgpu::TextureFormat,
    samples: u32,
    device: wgpu::Device,
    made: Arc<OnceLock<Pipelines>>,
    /// The window's backgrounds drawn once more: all that a copy without glass over it needs ([`ahead_of_copies`]).
    again: Arc<OnceLock<crate::background::AgainPipelines>>,
    asked: bool,
    at_once: bool,
}

struct Pipelines {
    around: wgpu::RenderPipeline,
    tone: wgpu::RenderPipeline,
    head: wgpu::RenderPipeline,
    edge: wgpu::RenderPipeline,
    inside: wgpu::RenderPipeline,
    part: wgpu::RenderPipeline,
    through: Option<Through>,
    layout: wgpu::BindGroupLayout,
    /// What passes under a head: its two blurs.
    passing: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

/// The same laid in the place of the page and not over it, in two draws: what is there goes, then it is added. In a window the desktop is seen
/// through, the page would be seen through the panel otherwise, sharp.
struct Through {
    around: [wgpu::RenderPipeline; 2],
    edge: [wgpu::RenderPipeline; 2],
    inside: [wgpu::RenderPipeline; 2],
    part: [wgpu::RenderPipeline; 2],
}

/// What takes away as much of what is drawn as the alpha says, and what adds to it ([`Through`]).
pub(crate) fn in_its_place() -> [wgpu::BlendState; 2] {
    let of = |src_factor, dst_factor| {
        let part = wgpu::BlendComponent { src_factor, dst_factor, operation: wgpu::BlendOperation::Add };
        wgpu::BlendState { color: part, alpha: part }
    };
    [of(wgpu::BlendFactor::Zero, wgpu::BlendFactor::OneMinusSrcAlpha), of(wgpu::BlendFactor::One, wgpu::BlendFactor::One)]
}

/// Room for the glass of a renderer (once per renderer): nothing is compiled until a page that opens one asks ([`ahead`]).
pub fn install_wgpu(device: &wgpu::Device, format: wgpu::TextureFormat, msaa_samples: u32, resources: &mut egui_wgpu::CallbackResources) {
    resources.insert(GlassResources { format, samples: msaa_samples.max(1), device: device.clone(), made: Arc::default(), again: Arc::default(), asked: false, at_once: false });
}

/// Has the pipelines made, for a page from which a panel of glass can open: they are there when it does. Costs nothing once
/// they are. (A window whose surfaces let something through asks in its first frame, [`finish`].)
pub fn ahead(ctx: &Context, textures: &Textures) {
    if textures.read().callback_resources.get::<GlassResources>().is_none_or(|g| g.asked || g.at_once) {
        return;
    }
    if let Some(make) = maker(textures) {
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new().name("orbiters-glass".into()).spawn(move || {
            make();
            ctx.request_repaint();
        });
    }
}

/// A renderer whose every frame is kept (pictures, the bench): the glass is there in the first frame that asks for it.
pub fn at_once(resources: &mut egui_wgpu::CallbackResources) {
    if let Some(g) = resources.get_mut::<GlassResources>() {
        g.at_once = true;
    }
}

#[cfg(test)]
pub(crate) fn not_at_once(resources: &mut egui_wgpu::CallbackResources) {
    if let Some(g) = resources.get_mut::<GlassResources>() {
        g.at_once = false;
    }
}

fn maker(textures: &Textures) -> Option<impl FnOnce() + Send + 'static> {
    let mut renderer = textures.write();
    let layout = renderer.callback_resources.get::<BackdropResources>()?.composite_layout.clone();
    let g = renderer.callback_resources.get_mut::<GlassResources>()?;
    g.asked = true;
    let (device, format, samples, made, again) = (g.device.clone(), g.format, g.samples, g.made.clone(), g.again.clone());
    let tries = Tries::of(&mut renderer.callback_resources);
    let make = move || {
        make_again(&device, &again)?;
        if made.get().is_none() {
            let _ = made.set(tries::make(&device, || Pipelines::new(&device, format, samples, &layout))?);
        }
        Ok(tries::done())
    };
    Some(move || {
        if let Err(refusal) = make() {
            tries.put_off("glass", refusal, make); // i18n: not shown (the log)
        }
    })
}

/// The window's backgrounds drawn once more, where that is not there yet.
fn make_again(device: &wgpu::Device, again: &OnceLock<crate::background::AgainPipelines>) -> Result<(), tries::Refusal> {
    if again.get().is_none() {
        let _ = again.set(tries::make(device, || crate::background::AgainPipelines::new(device))?);
    }
    Ok(())
}

/// Whether the window's backgrounds can be drawn into a copy that no glass lies over ([`crate::surroundings`]); has what that
/// takes made (once: `asked`) where it is not there yet, and wakes `ctx` when it is.
pub(crate) fn ahead_of_copies(ctx: &Context, textures: &Textures, asked: &mut bool) -> bool {
    let (device, again, at_once) = {
        let renderer = textures.read();
        let Some(g) = renderer.callback_resources.get::<GlassResources>() else { return false };
        if g.again.get().is_some() {
            return true;
        }
        (g.device.clone(), g.again.clone(), g.at_once)
    };
    if std::mem::replace(asked, true) {
        return false;
    }
    let (tries, there) = (Tries::of(&mut textures.write().callback_resources), again.clone());
    let make = move || {
        let make = move || make_again(&device, &again).map(|()| tries::done());
        if let Err(refusal) = make() {
            tries.put_off("copies of the background", refusal, make); // i18n: not shown (the log)
        }
    };
    if at_once {
        make();
        return there.get().is_some();
    }
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new().name("orbiters-copies".into()).spawn(move || {
        make();
        ctx.request_repaint();
    });
    false
}

/// Whether the glass is there; it is asked for otherwise, and `ctx` draws a frame when it is.
fn ready(ctx: &Context, textures: &Textures) -> bool {
    if !backdrop::there(textures) {
        return false;
    }
    let of = || textures.read().callback_resources.get::<GlassResources>().map_or((false, false, false), |g| (g.made.get().is_some(), g.at_once, g.asked));
    let (there, at_once, asked) = of();
    if there {
        return true;
    }
    if at_once {
        if let Some(make) = Some(()).filter(|_| !asked).and_then(|_| maker(textures)) {
            make();
        }
        return of().0;
    }
    ahead(ctx, textures);
    false
}

/// What draws the page around a panel ([`Composite::around`]).
pub(crate) fn around(resources: &egui_wgpu::CallbackResources, through: bool) -> Option<Vec<&wgpu::RenderPipeline>> {
    let made = resources.get::<GlassResources>()?.made.get()?;
    Some(match made.through.as_ref().filter(|_| through) {
        Some(t) => t.around.iter().collect(),
        None => vec![&made.around],
    })
}

/// The backgrounds behind the glass over `area`, to draw into its copy.
pub(crate) fn ground(device: &wgpu::Device, queue: &wgpu::Queue, resources: &mut egui_wgpu::CallbackResources, area: Rect, pass: u64) -> Vec<crate::background::Again> {
    let Some(made) = resources.get::<GlassResources>().map(|g| g.again.clone()) else { return Vec::new() };
    let Some(again) = made.get() else { return Vec::new() };
    crate::background::again(device, queue, resources, again, area, pass)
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
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("orbiters glass"), source: tries::text(source()) }); // i18n: not shown (names a graphics debugger shows)
        let laid = |groups: &[Option<&wgpu::BindGroupLayout>]| device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("orbiters glass"), bind_group_layouts: groups, immediate_size: 0 }); // i18n: not shown (names a graphics debugger shows)
        let picture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let passing = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("orbiters glass"), // i18n: not shown (names a graphics debugger shows)
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                picture(1),
                picture(2),
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("orbiters glass"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() }); // i18n: not shown (names a graphics debugger shows)
        let (page, whole, heads) = (laid(&[Some(behind)]), laid(&[Some(behind), Some(&layout)]), laid(&[Some(behind), Some(&layout), Some(&passing)]));
        let made = |whole: &wgpu::PipelineLayout, vertex: &str, fragment: &str, format: wgpu::TextureFormat, samples: u32, blend: Option<wgpu::BlendState>| {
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
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = |whole: &wgpu::PipelineLayout, vertex: &str, fragment: &str| made(whole, vertex, fragment, format, samples, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING));
        let through = crate::see_through::can_be().then(|| {
            let [away, add] = in_its_place();
            let two = |whole: &wgpu::PipelineLayout, vertex: &str, off: &str, on: &str| [made(whole, vertex, off, format, samples, Some(away)), made(whole, vertex, on, format, samples, Some(add))];
            Through {
                around: two(&page, "vs_around", "fs_composite_away", "fs_composite_add"),
                edge: two(&whole, "vs_edge", "fs_edge_away", "fs_edge"),
                inside: two(&whole, "vs_inside", "fs_inside_away", "fs_inside"),
                part: two(&whole, "vs_part", "fs_part_away", "fs_part"),
            }
        });
        Self {
            through,
            tone: made(&whole, "vs_main", "fs_tone", crate::blur::OFFSCREEN, 1, None),
            head: made(&heads, "vs_main", "fs_head", crate::blur::OFFSCREEN, 1, None),
            around: pipeline(&page, "vs_around", "fs_composite"),
            edge: pipeline(&whole, "vs_edge", "fs_edge"),
            inside: pipeline(&whole, "vs_inside", "fs_inside"),
            part: pipeline(&whole, "vs_part", "fs_part"),
            layout,
            passing,
            sampler,
        }
    }
}

/// Which of the pictures surfaces on the page are drawn with ([`surface`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Of {
    /// The window's background.
    Ground,
    /// That with what passes under the page's fixed heads.
    Heads,
}

/// Those pictures, in the renderer's resources.
#[derive(Default)]
struct Toned {
    all: [Picture; 2],
    /// Counts every picture made.
    version: u64,
    uniforms: Option<Drawn>,
    /// Each head's part of the second, and what it was made of; its place here is that of its uniforms.
    heads: Vec<(Id, HeadOf)>,
}

#[derive(Default)]
struct Picture {
    texture: Option<TextureId>,
    view: Option<wgpu::TextureView>,
    size: [u32; 2],
    /// [`Toned::version`] when it was made.
    version: u64,
    /// The copy it was made of, and what like.
    of: Option<(u64, [f32; 2], Material)>,
}

/// The heads whose uniforms there is room for (a page has two or three).
const HEADS: usize = 8;

type HeadOf = (u64, u64, [f32; 4], [f32; 2], Material);

/// Which pictures those are now, and when each was made.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TonedNow {
    all: [(Option<TextureId>, u64); 2],
    pub version: u64,
}

impl TonedNow {
    /// The texture `id` is one of them.
    pub(crate) fn holds(&self, id: &TextureId) -> bool {
        self.all.iter().any(|(t, _)| *t == Some(*id))
    }

    /// The texture `id` is one of them, and has not changed since something was drawn with it at version `seen`.
    pub(crate) fn same(&self, id: &TextureId, seen: u64) -> bool {
        self.all.iter().any(|(t, made)| *t == Some(*id) && *made <= seen)
    }
}

pub(crate) fn toned_now(resources: &egui_wgpu::CallbackResources) -> TonedNow {
    resources.get::<Toned>().map_or_else(TonedNow::default, |t| TonedNow { all: std::array::from_fn(|i| (t.all[i].texture, t.all[i].version)), version: t.version })
}

/// A picture of `size`, two of them one over the other, for egui to draw with; in the place of `old`.
pub(crate) fn toned(textures: &Textures, size: [u32; 2], old: Option<TextureId>, of: Of) -> Option<TextureId> {
    let mut renderer = textures.write();
    let device = renderer.callback_resources.get::<GlassResources>()?.device.clone();
    let limit = device.limits().max_texture_dimension_2d;
    let size = [size[0].min(limit), (size[1] * 2).min(limit)];
    let view = device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("orbiters surfaces"), // i18n: not shown (names a graphics debugger shows)
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: crate::blur::OFFSCREEN,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default());
    if let Some(old) = old {
        renderer.free_texture(&old);
    }
    let id = renderer.register_native_texture(&device, &view, wgpu::FilterMode::Linear);
    let t = renderer.callback_resources.entry::<Toned>().or_insert_with(Toned::default);
    t.version += 1;
    t.all[of as usize] = Picture { texture: Some(id), view: Some(view), size, version: t.version, of: None };
    if of == Of::Heads {
        t.heads.clear();
    }
    Some(id)
}

pub(crate) fn toned_away(textures: &Textures, id: TextureId) {
    let mut renderer = textures.write();
    renderer.free_texture(&id);
    let Some(t) = renderer.callback_resources.get_mut::<Toned>() else { return };
    for p in t.all.iter_mut().filter(|p| p.texture == Some(id)) {
        *p = Picture::default();
    }
    if t.all.iter().all(|p| p.texture.is_none()) {
        t.uniforms = None;
    }
    if t.all[Of::Heads as usize].texture.is_none() {
        t.heads.clear();
    }
}

/// Every frame of this renderer is kept ([`at_once`]): what is drawn must not depend on when a thread is done.
pub fn is_at_once(textures: &Textures) -> bool {
    textures.read().callback_resources.get::<GlassResources>().is_some_and(|g| g.at_once)
}

/// Makes that picture from the copy of the background `id`, the `made`th of all copies, where it is of another one: its two blurs
/// (pixels of the copy) as what comes through glass. True when it is the first in this picture.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tone(device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, resources: &mut egui_wgpu::CallbackResources, id: Id, made: u64, blurs: [f32; 2], material: &Material) -> bool {
    let Some(glass) = resources.get::<GlassResources>().map(|g| g.made.clone()) else { return false };
    let Some(pipelines) = glass.get() else { return false };
    let Some(reads) = resources.get::<BackdropResources>().and_then(|r| r.backdrops.get(&id)).and_then(Backdrop::reads).cloned() else { return false };
    let Some(toned) = resources.get_mut::<Toned>() else { return false };
    let picture = &mut toned.all[Of::Ground as usize];
    let Some(view) = picture.view.clone() else { return false };
    let of = Some((made, blurs, *material));
    if picture.of == of {
        return false;
    }
    let (first, size) = (picture.of.is_none(), picture.size);
    toned.version += 1;
    (picture.of, picture.version) = (of, toned.version);
    let drawn = toned.uniforms.get_or_insert_with(|| Drawn::new(device, &pipelines.layout, 2 + 2 * HEADS as u64));
    let half = size[1] / 2;
    let area = Rect::from_min_size(Pos2::ZERO, vec2(size[0] as f32, half as f32));
    let body = Body { rect: area, radius: 0.0, corners: Corners::Sharp, ppp: 1.0, lens: 1.0 };
    for (i, blur) in blurs.into_iter().enumerate() {
        let mut u = Uniforms::of(&body, material, area, Rect::NOTHING, 1.0);
        u.outer[2] = blur;
        queue.write_buffer(&drawn.uniforms, STRIDE * i as u64, bytemuck::bytes_of(&u));
    }
    let mut pass = backdrop::begin(encoder, &view, wgpu::Color::BLACK, None);
    pass.set_pipeline(&pipelines.tone);
    pass.set_bind_group(0, &reads, &[]);
    for i in 0..2u32 {
        pass.set_viewport(0.0, (i * half) as f32, size[0] as f32, half as f32, 0.0, 1.0);
        pass.set_bind_group(1, &drawn.bind, &[STRIDE as u32 * i]);
        pass.draw(0..3, 0..1);
    }
    first
}

/// Draws the part of the second picture that lies under the head `id` where it is of something else by now: the background, and over it
/// what passes under the head (`passing`: its widest blur and its smallest, the `blurs`th of the band's). `above`: how much of
/// the head lies over its bar, in points, where there is only the widest.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tone_head(device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, resources: &mut egui_wgpu::CallbackResources, on: &surface::OnHead, id: Id, blurs: u64, passing: [&wgpu::TextureView; 2], above: f32) {
    let Some(glass) = resources.get::<GlassResources>().map(|g| g.made.clone()) else { return };
    let Some(pipelines) = glass.get() else { return };
    let Some((reads, made)) = resources.get::<BackdropResources>().and_then(|r| r.backdrops.get(&surface::ground_id())).and_then(|b| Some((b.reads()?.clone(), b.made))) else { return };
    let Some(toned) = resources.get_mut::<Toned>() else { return };
    let picture = &mut toned.all[Of::Heads as usize];
    let Some(view) = picture.view.clone() else { return };
    let (size, half) = (picture.size, picture.size[1] / 2);
    let k = vec2(size[0] as f32, half as f32) / on.area.size();
    let part = [(on.band.left() - on.area.left()) * k.x, (on.band.top() - on.area.top()) * k.y, (on.band.right() - on.area.left()) * k.x, (on.band.bottom() - on.area.top()) * k.y];
    let of: HeadOf = (made, blurs, part, on.blurs, on.material);
    let slot = match toned.heads.iter().position(|(h, _)| *h == id) {
        Some(at) if toned.heads[at].1 == of => return,
        Some(at) => at,
        None => {
            if toned.heads.len() == HEADS {
                toned.heads.clear();
            }
            toned.heads.push((id, of));
            toned.heads.len() - 1
        }
    };
    toned.heads[slot].1 = of;
    toned.version += 1;
    picture.version = toned.version;
    let drawn = toned.uniforms.get_or_insert_with(|| Drawn::new(device, &pipelines.layout, 2 + 2 * HEADS as u64));
    let area = Rect::from_min_size(Pos2::ZERO, vec2(size[0] as f32, half as f32));
    let body = Body { rect: area, radius: 0.0, corners: Corners::Sharp, ppp: 1.0, lens: 1.0 };
    let at = 2 + 2 * slot as u64;
    for (i, blur) in on.blurs.into_iter().enumerate() {
        let mut u = Uniforms::of(&body, &on.material, area, Rect::NOTHING, 1.0);
        u.outer[2] = blur;
        u.part = part;
        (u.ramp[0], u.ramp[1], u.ramp[2]) = (i as f32, on.band.height(), above);
        queue.write_buffer(&drawn.uniforms, STRIDE * (at + i as u64), bytemuck::bytes_of(&u));
    }
    let entry = |binding, view| wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(view) };
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("orbiters glass"), // i18n: not shown (names a graphics debugger shows)
        layout: &pipelines.passing,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Sampler(&pipelines.sampler) }, entry(1, passing[0]), entry(2, passing[1])],
    });
    // (A texel more on each side: what bends reads a little past an element's edge.)
    let (left, top) = ((part[0].floor().max(1.0) as u32 - 1).min(size[0] - 1), (part[1].floor().max(1.0) as u32 - 1).min(half - 1));
    let (right, bottom) = ((part[2].ceil().max(0.0) as u32 + 1).clamp(left + 1, size[0]), (part[3].ceil().max(0.0) as u32 + 1).clamp(top + 1, half));
    let mut pass = backdrop::begin_over(encoder, &view);
    pass.set_pipeline(&pipelines.head);
    pass.set_bind_group(0, &reads, &[]);
    pass.set_bind_group(2, &group, &[]);
    for i in 0..2u32 {
        pass.set_viewport(0.0, (i * half) as f32, size[0] as f32, half as f32, 0.0, 1.0);
        pass.set_scissor_rect(left, i * half + top, right - left, bottom - top);
        pass.set_bind_group(1, &drawn.bind, &[(STRIDE * (at + u64::from(i))) as u32]);
        pass.draw(0..3, 0..1);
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
    veil: [f32; 4],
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
            ramp: [0.0, 0.0, 0.0, match body.corners { Corners::Squircle => 0.0, Corners::Rounded => 1.0, Corners::Bevel => 2.0, Corners::Rabbet => 3.0, Corners::Sharp => 4.0 }],
            outer: [m.outer * k, m.outer_depth * k, m.blur * ppp * backdrop::DENSITY, m.clear],
            tone: [m.low, m.high, m.slope, m.saturation],
            tint: [r, g, b, m.tint],
            rim: [m.rim, m.rim_base, m.rim_width * ppp, m.glow],
            light: [light.x, light.y, m.ceiling(), GLOW_REACH * k],
            inside: if inside.is_positive() { [inside.min.x, inside.min.y, inside.max.x, inside.max.y] } else { [0.0; 4] },
            part: [0.0; 4],
            veil: of_the_desktop().map_or([0.0, 0.0, 0.0, 1.0], |(c, a)| {
                let [r, g, b] = [c.r(), c.g(), c.b()].map(|c| f32::from(c) / 255.0);
                [r, g, b, a]
            }),
        }
    }
}

/// A panel's parts on the GPU, kept with its page's copy.
pub(crate) struct Drawn {
    uniforms: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

impl Drawn {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, parts: u64) -> Self {
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor { label: Some("orbiters glass"), size: STRIDE * parts, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }); // i18n: not shown (names a graphics debugger shows)
        let one = wgpu::BufferBinding { buffer: &uniforms, offset: 0, size: wgpu::BufferSize::new(std::mem::size_of::<Uniforms>() as u64) };
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("orbiters glass"), layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(one) }] }); // i18n: not shown (names a graphics debugger shows)
        Drawn { uniforms, bind }
    }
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
        let drawn = backdrop.glass.get_or_insert_with(|| Drawn::new(device, &pipelines.layout, PARTS as u64));
        queue.write_buffer(&drawn.uniforms, STRIDE * self.slot as u64, bytemuck::bytes_of(&self.uniforms));
        Vec::new()
    }

    fn paint(&self, _: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let Some(pipelines) = resources.get::<GlassResources>().and_then(|g| g.made.get()) else { return };
        let Some(backdrop) = resources.get::<BackdropResources>().and_then(|r| r.backdrops.get(&self.id)) else { return };
        let (Some(reads), Some(drawn)) = (Backdrop::reads(backdrop), &backdrop.glass) else { return };
        pass.set_bind_group(0, reads, &[]);
        pass.set_bind_group(1, &drawn.bind, &[(STRIDE * self.slot as u64) as u32]);
        let mut draw = |vertices: u32, over: &wgpu::RenderPipeline, instead: Option<&[wgpu::RenderPipeline; 2]>| {
            for pipeline in instead.map_or(std::slice::from_ref(over), |two| two) {
                pass.set_pipeline(pipeline);
                pass.draw(0..vertices, 0..1);
            }
        };
        let through = pipelines.through.as_ref().filter(|_| self.uniforms.veil[3] < 1.0);
        if self.what == What::Part {
            return draw(4, &pipelines.part, through.map(|t| &t.part));
        }
        draw(10, &pipelines.edge, through.map(|t| &t.edge));
        if self.what == What::Body && self.uniforms.inside[2] > self.uniforms.inside[0] {
            draw(4, &pipelines.inside, through.map(|t| &t.inside));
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
