//! One object that changes shape: what is pressed (a row, a card, a button) and the window it opens into are the same
//! thing. What both of them show (the picture, the name, the icon, the background) is drawn once and travels from its
//! place in the one to its place in the other, with its size, corners and colour; what only one of them has fades near
//! its own place, never scaled. It ends in one small bounce of the whole, both ways, which runs out into the exact
//! place of rest.
//!
//! Both sides name their parts, and that is all they do:
//!
//! - The source draws itself through [`source`]: [`Taking::part`] for each part, [`Taking::done`] at the end. While a
//!   window is out of it, what it drew is taken off the page (its place stays, empty) and goes to the window.
//! - The window asks [`window`] where it is this frame, paints itself with [`Frame::paint`] and draws its content with
//!   the same names through its [`Flight`] ([`Flight::part`]), which any code that draws in the window finds with
//!   [`flight`]. A name that only one side has is simply its own.
//!
//! The two meet by where the source is when it is pressed (`origin`), and stay together by the source's id: it may be
//! scrolled, resized or sorted elsewhere meanwhile, and closing goes to where it is then. Gone, the window closes
//! calmly where it stands. The source is not told anything and nothing is recorded while no window is out: a lookup in
//! an empty list.
//!
//! The first pass only binds the two (the source is still in its place, the window not there yet), so the first moving
//! frame follows a frame that is exactly the page at rest; the last one is the source as it is, drawn by the window.

use crate::anim::{self, Spring};
use crate::glass::{self, Pane};
use crate::{morph, paint, retro, theme, widgets};
use egui::emath::TSTransform;
use egui::layers::ShapeIdx;
use egui::{pos2, vec2, Align2, Color32, Context, Id, LayerId, Painter, Pos2, Rect, Shape, TextureId, Vec2};
use std::hash::{Hash as _, Hasher as _};
use std::sync::{Arc, Mutex, PoisonError};

/// How far past its place a window goes as it opens, in points, at the most: what one sees of the bounce, whatever its size.
pub const OPEN_BOUNCE: f32 = 14.0;
/// The same as it lands on its source, at the most, and of the source's lower side: a small button is not squashed by it.
const LAND_BOUNCE: f32 = 12.0;
const LAND_SHARE: f32 = 0.15;
/// Progress at which what both sides draw goes over from the source's own drawing to the window's.
const HALF: f32 = 0.5;

/// A picture that fills its rect whatever its shape: cropped, never stretched, and more or less of it from the left to
/// the right (a banner thins out under a row's words).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picture {
    pub texture: TextureId,
    /// The texture's own size.
    pub size: Vec2,
    pub fit: Fit,
    /// How much larger than its rect it lies in it (one that comes a little closer under the pointer).
    pub zoom: f32,
    /// Corner radii as for quarter circles: top left, top right, bottom right, bottom left.
    pub corners: [f32; 4],
    /// How much of it shows, from its left end to its right in even steps.
    pub shown: [f32; STEPS],
}

/// How a [`Picture`] lies in its rect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Over all of it.
    Cover,
    /// As high as it, at its right end, in its own proportions (VRChat's nameplates).
    End,
}

pub const STEPS: usize = 11;

impl Picture {
    pub fn new(texture: TextureId, size: Vec2, fit: Fit, corners: [f32; 4]) -> Self {
        Self { texture, size, fit, zoom: 1.0, corners, shown: [1.0; STEPS] }
    }

    pub fn zoom(mut self, zoom: f32) -> Self {
        self.zoom = zoom;
        self
    }

    /// How much of it shows `at` each place across it, 0 its left end, 1 its right.
    pub fn shown(mut self, at: impl Fn(f32) -> f32) -> Self {
        self.shown = std::array::from_fn(|i| at(i as f32 / (STEPS - 1) as f32));
        self
    }

    /// Where it lies in `rect`, and which part of it.
    pub fn laid(&self, rect: Rect) -> (Rect, Rect) {
        let size = self.size.max(Vec2::splat(1.0));
        match self.fit {
            Fit::Cover => {
                let (pic, room) = (size.x / size.y, rect.width() / rect.height().max(0.001));
                let part = if room > pic { vec2(1.0, pic / room) } else { vec2(room / pic, 1.0) };
                (rect, Rect::from_center_size(pos2(0.5, 0.5), part / self.zoom.max(1.0)))
            }
            Fit::End => {
                let whole = rect.height() * size.x / size.y;
                let w = whole.min(rect.width());
                (Rect::from_min_max(pos2(rect.right() - w, rect.top()), rect.max), Rect::from_min_max(pos2(1.0 - (w / whole.max(0.001)).clamp(0.0, 1.0), 0.0), pos2(1.0, 1.0)))
            }
        }
    }

    pub fn paint(&self, p: &Painter, rect: Rect) {
        if !rect.is_positive() || !p.clip_rect().intersects(rect) {
            return;
        }
        let points = points(rect, self.corners);
        let (at, uv) = self.laid(rect);
        let last = (STEPS - 1) as f32;
        let shown = |x: f32| {
            let k = ((x - at.left()) / at.width().max(0.001)).clamp(0.0, 1.0) * last;
            let i = (k as usize).min(STEPS - 2);
            self.shown[i] + (self.shown[i + 1] - self.shown[i]) * (k - i as f32)
        };
        if self.fit == Fit::Cover && self.shown.iter().all(|s| *s >= 1.0) {
            paint::texture_in(p, &points, at, self.texture, uv, Color32::WHITE);
            return;
        }
        let stops: [f32; STEPS] = std::array::from_fn(|i| at.left() + at.width() * i as f32 / last);
        // (Of one that lies at the end, nothing before its own left end.)
        paint::texture_graded(p, &points, at, self.texture, uv, paint::Along::Across, &stops, |q| if q.x < at.left() - 0.5 { Color32::TRANSPARENT } else { theme::white(shown(q.x)) });
    }

    /// Between this and `to`.
    fn towards(&self, to: &Self, t: f32) -> Self {
        let near = if t < HALF { self } else { to };
        Self {
            texture: near.texture,
            size: near.size,
            fit: near.fit,
            zoom: lerp(self.zoom, to.zoom, t),
            corners: std::array::from_fn(|i| lerp(self.corners[i], to.corners[i], t)),
            shown: std::array::from_fn(|i| lerp(self.shown[i], to.shown[i], t)),
        }
    }
}

/// A part as one side draws it.
#[derive(Clone)]
struct Part {
    rect: Rect,
    clip: Rect,
    /// How much of it that side shows (someone offline is fainter in their row).
    alpha: f32,
    drawn: Drawn,
}

#[derive(Clone)]
enum Drawn {
    Shapes(Vec<Shape>),
    Picture(Picture),
    Wash(Wash),
}

/// Colour that fills its rect whatever its shape: `at` is told the place in it, 0 to 1 both ways.
#[derive(Clone)]
pub struct Wash {
    /// As a [`Picture`]'s.
    pub corners: [f32; 4],
    pub at: Arc<dyn Fn(Vec2) -> Color32 + Send + Sync>,
}

impl Wash {
    /// The shade over a picture, from its top (0) to its bottom (1).
    pub fn down(corners: [f32; 4], stops: &[(f32, Color32)]) -> Self {
        let shade = paint::Gradient::new(pos2(0.0, 0.0), pos2(0.0, 1.0), stops);
        Self::new(corners, move |q| shade.color(q.to_pos2()))
    }

    pub fn new(corners: [f32; 4], at: impl Fn(Vec2) -> Color32 + Send + Sync + 'static) -> Self {
        Self { corners, at: Arc::new(at) }
    }

    pub fn paint(&self, p: &Painter, rect: Rect) {
        self.towards(self, 0.0, p, rect);
    }

    /// Between this and `to`.
    fn towards(&self, to: &Self, t: f32, p: &Painter, rect: Rect) {
        if !rect.is_positive() {
            return;
        }
        let corners = std::array::from_fn(|i| lerp(self.corners[i], to.corners[i], t));
        paint::fill_convex(p, &points(rect, corners), |q| {
            let q = (q - rect.min) / rect.size();
            if t == 0.0 { (self.at)(q) } else if t == 1.0 { (to.at)(q) } else { theme::mix((self.at)(q), (to.at)(q), t) }
        });
    }
}

/// The outline of what fills `rect`, `corners` as for quarter circles.
fn points(rect: Rect, corners: [f32; 4]) -> Vec<Pos2> {
    let [a, b, c, d] = corners;
    let same = a == b && b == c && c == d;
    Some(()).filter(|_| same).and_then(|_| retro::card_outline(rect, a)).unwrap_or_else(|| paint::squircle_points_corners(rect, corners.map(theme::squircle)))
}

/// What the source is drawn on: its own outline and colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    pub rect: Rect,
    /// As for a quarter circle.
    pub radius: f32,
    pub fill: Color32,
    /// Drawn with egui's round corners (a pill), not the interface's own.
    pub round: bool,
}

/// A source as it drew itself in this pass, off its page.
struct Source {
    rect: Rect,
    clip: Rect,
    ground: Option<Ground>,
    parts: Vec<(&'static str, Part)>,
    /// All it has besides: what it drew before its first part, and after.
    under: Vec<(Rect, Shape)>,
    over: Vec<(Rect, Shape)>,
}

#[derive(Clone)]
struct Claim {
    window: Id,
    origin: Rect,
    /// The same thing shown elsewhere too (a friend in two groups of the list).
    who: Option<Id>,
    key: Option<Id>,
    /// The pass the window last asked in, and the one the source last drew itself in.
    asked: u64,
    seen: u64,
    source: Option<Arc<Source>>,
}

fn claims_id() -> Id {
    Id::unique("orbiters-shared-claims")
}

/// What a source draws itself through. Nothing is recorded unless a window is out of it.
pub struct Taking {
    on: Option<Box<Rec>>,
}

struct Rec {
    window: Id,
    key: Id,
    layer: LayerId,
    first: ShapeIdx,
    /// How many shapes there were before its first part.
    under: Option<ShapeIdx>,
    source: Source,
}

impl Rec {
    /// A part is drawn next.
    fn begins(&mut self, p: &Painter) {
        self.under.get_or_insert_with(|| next(p.ctx(), self.layer));
    }
}

fn next(ctx: &Context, layer: LayerId) -> ShapeIdx {
    ctx.graphics_mut(|g| g.entry(layer).next_idx())
}

/// The shapes of `layer` from `first` on (up to `end`), taken off it.
fn take(ctx: &Context, layer: LayerId, first: ShapeIdx, end: Option<ShapeIdx>) -> Vec<(Rect, Shape)> {
    ctx.graphics_mut(|g| {
        let list = g.entry(layer);
        let mut out = Vec::new();
        for i in first.0..end.unwrap_or_else(|| list.next_idx()).0 {
            list.mutate_shape(ShapeIdx(i), |s| {
                if !matches!(s.shape, Shape::Noop) {
                    out.push((s.clip_rect, std::mem::replace(&mut s.shape, Shape::Noop)));
                }
            });
        }
        out
    })
}

/// Begins the drawing of the source `key`, which is at `rect` (its rect at rest: a press that makes it smaller is not
/// part of it). `who`: whom or what it shows, where the same may be shown at several places.
pub fn source(p: &Painter, key: Id, who: Option<Id>, rect: Rect) -> Taking {
    let ctx = p.ctx();
    let pass = ctx.cumulative_pass_nr();
    let window = ctx.data_mut(|d| {
        let list = d.get_temp_mut_or_default::<Vec<Claim>>(claims_id());
        if list.is_empty() {
            return None;
        }
        list.retain(|c| c.asked + 2 >= pass);
        let claim = list.iter_mut().find(|c| match c.key {
            Some(k) => k == key || (c.seen + 1 < pass && who.is_some() && c.who == who),
            None => same_place(c.origin, rect),
        })?;
        // (Its place in the list was taken by another of the same: that one from now on.)
        claim.key = Some(key);
        claim.seen = pass;
        Some(claim.window)
    });
    let Some(window) = window else { return Taking { on: None } };
    let layer = p.layer_id();
    let source = Source { rect, clip: p.clip_rect(), ground: None, parts: Vec::new(), under: Vec::new(), over: Vec::new() };
    Taking { on: Some(Box::new(Rec { window, key, layer, first: next(ctx, layer), under: None, source })) }
}

impl Taking {
    /// What no window opens from: its parts are drawn as they come.
    pub fn straight() -> Self {
        Self { on: None }
    }

    /// It is out in a window: its place on the page is empty.
    pub fn is_out(&self) -> bool {
        self.on.is_some()
    }

    /// Its own ground, drawn by `draw`: the window's surface grows out of it.
    pub fn ground(&mut self, p: &Painter, ground: Ground, draw: impl FnOnce(&Painter)) {
        match &mut self.on {
            Some(rec) => rec.source.ground = Some(Ground { fill: ground.fill.gamma_multiply(p.opacity()), ..ground }),
            None => draw(p),
        }
    }

    /// The part `name`, drawn by `draw`, which says where.
    pub fn part(&mut self, name: &'static str, p: &Painter, draw: impl FnOnce(&Painter) -> Rect) -> Rect {
        let Some(rec) = &mut self.on else { return draw(p) };
        rec.begins(p);
        let (rect, shapes) = drawn_apart(p, draw);
        rec.source.parts.push((name, Part { rect, clip: p.clip_rect(), alpha: p.opacity(), drawn: Drawn::Shapes(shapes) }));
        rect
    }

    /// The part `name`: a picture that fills `rect`.
    pub fn picture(&mut self, name: &'static str, p: &Painter, rect: Rect, picture: Picture) {
        match &mut self.on {
            Some(rec) => {
                rec.begins(p);
                rec.source.parts.push((name, Part { rect, clip: p.clip_rect(), alpha: p.opacity(), drawn: Drawn::Picture(picture) }));
            }
            None => picture.paint(p, rect),
        }
    }

    /// The part `name`: colour that fills `rect`.
    pub fn wash(&mut self, name: &'static str, p: &Painter, rect: Rect, wash: Wash) {
        match &mut self.on {
            Some(rec) => {
                rec.begins(p);
                rec.source.parts.push((name, Part { rect, clip: p.clip_rect(), alpha: p.opacity(), drawn: Drawn::Wash(wash) }));
            }
            None => wash.paint(p, rect),
        }
    }

    /// [`widgets::text_truncated`] as the part `name`.
    pub fn text(&mut self, name: &'static str, p: &Painter, pos: Pos2, anchor: Align2, txt: &theme::Txt, max_width: f32) -> Rect {
        self.part(name, p, |p| widgets::text_truncated(p, pos, anchor, txt, max_width))
    }

    /// All of it is drawn.
    pub fn done(self, p: &Painter) {
        let Some(mut rec) = self.on else { return };
        let ctx = p.ctx();
        rec.source.under = take(ctx, rec.layer, rec.first, rec.under);
        rec.source.over = take(ctx, rec.layer, rec.first, None);
        let source = Arc::new(rec.source);
        ctx.data_mut(|d| {
            if let Some(c) = d.get_temp_mut_or_default::<Vec<Claim>>(claims_id()).iter_mut().find(|c| c.window == rec.window && c.key == Some(rec.key)) {
                c.source = Some(source);
            }
        });
    }
}

/// What `draw` draws with all of its colour and uncut, off its layer.
fn drawn_apart(p: &Painter, draw: impl FnOnce(&Painter) -> Rect) -> (Rect, Vec<Shape>) {
    let mut q = p.with_clip_rect(Rect::EVERYTHING);
    q.set_opacity(1.0);
    let first = next(p.ctx(), p.layer_id());
    let rect = draw(&q);
    (rect, take(p.ctx(), p.layer_id(), first, None).into_iter().map(|(_, s)| s).collect())
}

/// Something drawn by other means than egui's (a ball of a graph) that a window may open from: whether one is out of
/// it, in which case it is not drawn in its place, and `draw` draws its part `name` and says where.
pub fn offer(p: &Painter, key: Id, who: Option<Id>, rect: Rect, radius: f32, name: &'static str, draw: impl FnOnce(&Painter) -> Rect) -> bool {
    let mut taking = source(p, key, who, rect);
    if !taking.is_out() {
        return false;
    }
    taking.ground(p, Ground { rect, radius, fill: Color32::TRANSPARENT, round: true }, |_| {});
    taking.part(name, p, draw);
    taking.done(p);
    true
}

/// What the window `id` was opened from draws itself for it ([`source`]).
pub fn is_bound(ctx: &Context, id: Id) -> bool {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Claim>>(claims_id()).iter().any(|c| c.window == id && c.source.is_some()))
}

/// The opening the window `id` is in (each has a number of its own), once it is on its way: before that it is laid out
/// unseen.
pub fn opening(ctx: &Context, id: Id) -> Option<u64> {
    ctx.data(|d| d.get_temp::<Held>(id.with("shared-held"))).filter(|h| h.leaves).map(|h| h.since)
}

/// Something more on the source `key` after its [`Taking::done`] (a mark at a button's corner): it goes with it.
pub fn along(p: &Painter, key: Id, draw: impl FnOnce(&Painter)) {
    let (ctx, layer) = (p.ctx(), p.layer_id());
    if !is_out(ctx, key) {
        return draw(p);
    }
    let first = next(ctx, layer);
    draw(p);
    let mut shapes = take(ctx, layer, first, None);
    ctx.data_mut(|d| {
        let source = d.get_temp_mut_or_default::<Vec<Claim>>(claims_id()).iter_mut().find(|c| c.key == Some(key)).and_then(|c| c.source.as_mut());
        if let Some(source) = source.and_then(Arc::get_mut) {
            source.over.append(&mut shapes);
        }
    });
}

/// The names of what most things that open a window have, and the window's heading too ([`crate::dialog`]).
pub const ICON: &str = "icon";
pub const TITLE: &str = "title";

/// Whether a window is out of the source `key`, or is about to be.
pub fn is_out(ctx: &Context, key: Id) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Claim>>(claims_id()).iter().any(|c| c.key == Some(key) && c.asked + 2 >= pass))
}

/// Either side of the two, for what draws the same things in both (a card's picture, the window's).
pub trait Side {
    fn shares(&mut self, name: &'static str, p: &Painter, draw: impl FnOnce(&Painter) -> Rect) -> Rect;
    fn shares_picture(&mut self, name: &'static str, p: &Painter, rect: Rect, picture: Picture);
    fn shares_wash(&mut self, name: &'static str, p: &Painter, rect: Rect, wash: Wash);
}

impl Side for Taking {
    fn shares(&mut self, name: &'static str, p: &Painter, draw: impl FnOnce(&Painter) -> Rect) -> Rect {
        self.part(name, p, draw)
    }
    fn shares_picture(&mut self, name: &'static str, p: &Painter, rect: Rect, picture: Picture) {
        self.picture(name, p, rect, picture);
    }
    fn shares_wash(&mut self, name: &'static str, p: &Painter, rect: Rect, wash: Wash) {
        self.wash(name, p, rect, wash);
    }
}

impl Side for Flight {
    fn shares(&mut self, name: &'static str, p: &Painter, draw: impl FnOnce(&Painter) -> Rect) -> Rect {
        self.part(name, p, draw)
    }
    fn shares_picture(&mut self, name: &'static str, p: &Painter, rect: Rect, picture: Picture) {
        self.picture(name, p, rect, picture);
    }
    fn shares_wash(&mut self, name: &'static str, p: &Painter, rect: Rect, wash: Wash) {
        self.wash(name, p, rect, wash);
    }
}

/// Where a window is on its way this frame.
#[derive(Clone)]
pub struct Frame {
    /// Its bounds now, its corner radius as for a quarter circle.
    pub rect: Rect,
    pub radius: f32,
    /// 0 its source, 1 open; a little past either as it bounces.
    pub t: f32,
    /// Opacity of what only the window has, and what it is moved by from where it is laid out once open.
    pub content: f32,
    pub shift: Vec2,
    /// How far the page behind it is dimmed, 0 to 1.
    pub dim: f32,
    /// Back in its source: drop it after drawing this frame.
    pub closed: bool,
    /// At rest where it opened.
    pub landed: bool,
    alpha: f32,
    clip: Rect,
    /// Its shadow: how far down it lies, how wide it spreads, how dark (none: as a glass window's).
    shadow: Option<(f32, f32, f32)>,
    flight: Flight,
}

/// What a window's content is drawn through while it is on its way ([`Flight::part`]); at rest, straight.
#[derive(Clone, Default)]
pub struct Flight(Option<Arc<Fly>>);

struct Fly {
    t: f32,
    /// Bound to nothing yet: the source is still in its place and draws itself.
    waits: bool,
    source: Option<Arc<Source>>,
    /// The source's way from where it was to where it is (it moved meanwhile), and how what is the source's alone, and
    /// the window's alone, go past their places with the whole.
    home: Vec2,
    under: TSTransform,
    over: TSTransform,
    shift: Vec2,
    now: Rect,
    fin: Rect,
    /// The parts the window has drawn: the others are the source's alone.
    met: Mutex<Vec<&'static str>>,
    /// The first shape of the window's content, and those of its parts: they go their own way.
    content: Mutex<(Option<(LayerId, ShapeIdx)>, Vec<std::ops::Range<usize>>)>,
}

/// Notes the shapes drawn while it lives as a part's.
struct Own<'a> {
    fly: &'a Fly,
    ctx: Context,
    layer: LayerId,
    first: usize,
}

impl<'a> Own<'a> {
    fn begins(fly: &'a Fly, p: &Painter) -> Self {
        Self { fly, ctx: p.ctx().clone(), layer: p.layer_id(), first: next(p.ctx(), p.layer_id()).0 }
    }
}

impl Drop for Own<'_> {
    fn drop(&mut self) {
        let end = next(&self.ctx, self.layer).0;
        self.fly.content.lock().unwrap_or_else(PoisonError::into_inner).1.push(self.first..end);
    }
}

#[derive(Clone, Copy, Default)]
struct Held {
    /// The pass it began in: each opening has springs of its own.
    since: u64,
    waited: u32,
    leaves: bool,
    lost: bool,
}

/// `base` with the damping with which it goes past its goal by `share` of the way, once.
pub fn bouncing(base: Spring, share: f32) -> Spring {
    let ln = share.clamp(0.0005, 0.5).ln();
    let zeta = -ln / (std::f32::consts::PI.powi(2) + ln * ln).sqrt();
    // (What stepping it at 240 a second takes off by itself.)
    let omega = (base.stiffness / base.mass).sqrt();
    let zeta = (zeta - 0.4 * omega / 240.0).max(0.1);
    Spring { damping: 2.0 * zeta * (base.stiffness * base.mass).sqrt(), ..base }
}

/// The longest way an edge goes between the two.
fn way(a: Rect, b: Rect) -> f32 {
    [a.left() - b.left(), a.right() - b.right(), a.top() - b.top(), a.bottom() - b.bottom()].into_iter().fold(1.0, |m, d| m.max(d.abs()))
}

/// The spring something goes on between `from` and `target`: it ends in one bounce that is as large to the eye whatever
/// the way, and never beyond the window's edge.
fn way_spring(screen: Rect, from: Rect, target: Rect, open: bool) -> Spring {
    let margin = [target.left() - screen.left(), screen.right() - target.right(), target.top() - screen.top(), screen.bottom() - target.bottom()].into_iter().fold(f32::MAX, f32::min);
    let points = if open { OPEN_BOUNCE.min((margin - 2.0).max(1.0)) } else { (LAND_SHARE * from.width().min(from.height())).clamp(2.0, LAND_BOUNCE) };
    bouncing(Spring::EXPAND, (points / way(from, target)).min(0.12))
}

/// [`morph::travel`] on the way of [`window`], for a window that is not one of them: the same bounce as it opens, and as
/// it lands its source gives ([`morph::Travel::landing`]) with the speed it arrives with.
pub fn travel(ctx: &Context, id: Id, open: bool, from: Rect, target: Rect) -> morph::Travel {
    let known = from.is_finite() && target.is_finite();
    let spring = if known { way_spring(ctx.content_rect(), from, target, open) } else { Spring::EXPAND };
    let t = anim::spring_eps(ctx, id.with("shared-t"), [0.0], [if open { 1.0 } else { 0.0 }], spring, 1e-4)[0];
    let landed = !open && t < 0.0;
    let landing = if landed && known { 1.0 + t * (target.width() - from.width()).max(0.0) / from.width().max(1.0) } else { 1.0 };
    morph::Travel { t: t.max(0.0), landing: landing.max(0.9), landed, done: !open && t == 0.0 }
}

/// `at` where the whole it is part of is `now`, in its own proportions: as much larger or smaller as the side that changes less.
fn whole(at: Rect, now: Rect) -> TSTransform {
    let (w, h) = (now.width() / at.width().max(1.0), now.height() / at.height().max(1.0));
    let s = if (w - 1.0).abs() < (h - 1.0).abs() { w } else { h }.clamp(0.8, 1.2);
    TSTransform::new(now.center().to_vec2() - at.center().to_vec2() * s, s)
}

/// The window `id` this frame, on its way out of `origin` (where what was pressed is) to `target`, or back while not
/// `open`. `who`: whom or what it shows ([`source`]). `id` must be new for each opening; turned back while it closes, it
/// goes on from where it is. Call it every frame until [`Frame::closed`].
pub fn window(ctx: &Context, id: Id, origin: Rect, who: Option<Id>, target: Rect, radius: f32, open: bool) -> Frame {
    let pass = ctx.cumulative_pass_nr();
    let held_id = id.with("shared-held");
    let mut held = ctx.data(|d| d.get_temp::<Held>(held_id)).unwrap_or_default();
    let (source, seen, known) = ctx.data_mut(|d| {
        let list = d.get_temp_mut_or_default::<Vec<Claim>>(claims_id());
        let at = list.iter().position(|c| c.window == id && c.asked + 2 >= pass);
        if at.is_none() {
            list.retain(|c| c.window != id);
        }
        let claim = match at {
            Some(i) => &mut list[i],
            None => {
                list.push(Claim { window: id, origin, who, key: None, asked: pass, seen: 0, source: None });
                list.last_mut().expect("just put there")
            }
        };
        claim.asked = pass;
        (claim.source.clone(), claim.seen, at.is_some())
    });
    // (One dropped without being closed, a page left meanwhile, opens again from the start.)
    if !known {
        held = Held { since: pass, ..Default::default() };
    }
    // (A source drawn after its window is a pass behind.)
    let there = source.is_some() && seen + 1 >= pass;
    if !held.leaves {
        held.leaves = there || held.waited >= 2 || !anim::is_live(ctx);
        held.waited += 1;
        if !held.leaves {
            ctx.request_repaint();
        }
    }
    let bound = source.is_some();
    // Gone while the window was open: it closes where it is. Back again before that, into it after all.
    held.lost = bound && !there && (held.lost || !open);
    // (Its ground as it is drawn: a little smaller while it is still pressed.)
    let home_now = if there { source.as_ref().map_or(origin, |s| s.ground.map_or(s.rect, |g| g.rect)) } else { origin };
    // It moved on the way back (a list scrolled): followed, not jumped to.
    let at = home_now.is_finite().then(|| {
        let goal = [home_now.center().x, home_now.center().y];
        if held.leaves && !held.lost { anim::spring_from(ctx, id.with(("shared-home", held.since)), goal, goal, Spring::EXPAND) } else { goal }
    });
    let home = at.map_or(Vec2::ZERO, |[x, y]| pos2(x, y) - home_now.center());
    let from = if home_now.is_finite() && home_now.is_positive() { home_now.translate(home) } else { Rect::from_center_size(target.center(), target.size() * 0.96) };

    let screen = ctx.content_rect();
    let spring = way_spring(screen, from, target, open);
    let goal = if open && held.leaves { 1.0 } else { 0.0 };
    let t = anim::spring_eps(ctx, id.with(("shared-t", held.since)), [0.0], [goal], spring, 1e-4)[0];
    let closed = !open && ((t == 0.0 && home.length() < 0.05) || (held.lost && t <= 0.0));
    if closed {
        ctx.data_mut(|d| {
            d.remove_temp::<Held>(held_id);
            d.get_temp_mut_or_default::<Vec<Claim>>(claims_id()).retain(|c| c.window != id);
        });
    } else {
        ctx.data_mut(|d| d.insert_temp(held_id, held));
    }
    let waits = !held.leaves;
    let fades = morph::smoothstep(0.42, 0.92, t);
    if held.lost {
        let k = t.clamp(0.0, 1.0);
        let alpha = morph::smoothstep(0.0, 0.9, k);
        let rect = Rect::from_center_size(target.center(), target.size() * (0.96 + 0.04 * k));
        return Frame { rect, radius, t: k, content: alpha, shift: Vec2::ZERO, dim: alpha, closed, landed: t == 1.0, alpha, clip: screen, shadow: None, flight: Flight(None) };
    }
    let k = t.clamp(0.0, 1.0);
    let rect = lerp_rect(from, target, t);
    let ground = source.as_ref().and_then(|s| s.ground);
    let round = ground.map_or((from.height() * 0.5).min(18.0), |g| g.radius);
    let shift = rect.center() - target.center();
    let landed = t == 1.0;
    let clip = match &source {
        Some(s) if !landed => lerp_rect(s.clip.translate(home), screen, k),
        _ => screen,
    };
    // Past its place the whole goes and grows (or gives) as one, its words with it.
    let under = if t < 0.0 { whole(from, rect) } else { TSTransform::IDENTITY };
    let over = if t > 1.0 { whole(target.translate(shift), rect) } else { TSTransform::IDENTITY };
    let fly = (!landed).then(|| Arc::new(Fly { t, waits, source: source.clone(), home, under, over, shift, now: rect, fin: target, met: Mutex::default(), content: Mutex::default() }));
    if !bound && !open && t < 0.0 {
        // What it lands on draws itself: it takes on what is left of the way.
        morph::land(ctx, origin, 1.0 + 4.0 * t);
    }
    Frame {
        rect,
        radius: lerp(round, radius, k),
        t,
        content: if waits { 0.0 } else { fades },
        shift,
        dim: k,
        closed,
        landed,
        alpha: if waits { 0.0 } else { morph::smoothstep(0.0, 0.14, t) },
        clip,
        shadow: None,
        flight: Flight(fly),
    }
}

impl Frame {
    /// A card of the page that grows over the page (a list into a view of its own): what it was is seen under it longer,
    /// and it lies on the page as a card does, without a window's shadow.
    pub fn of_a_card(mut self) -> Self {
        self.alpha = if self.t == 1.0 { 1.0 } else { morph::smoothstep(0.0, 0.45, self.t) };
        self.shadow(0.0, 0.0, 0.0)
    }

    pub fn shadow(mut self, down: f32, wide: f32, dark: f32) -> Self {
        self.shadow = Some((down, wide, dark));
        self
    }

    pub fn flight(&self) -> Flight {
        self.flight.clone()
    }

    /// The window's surface over `page`, and what of its source is still seen on it. `usual`: its colour where frames are of
    /// one colour; `was`: the colour of a source that draws nothing for it ([`source`]).
    pub fn paint(&self, painter: &Painter, page: glass::Page, usual: Color32, was: Option<Color32>) -> Pane {
        let p = painter.with_clip_rect(self.clip.intersect(painter.clip_rect()));
        let (down, wide, dark) = self.shadow.unwrap_or((24.0, 60.0, if page.is_glass() { 0.6 } else { 0.55 }));
        if dark > 0.0 {
            paint::shadow(&p, self.rect, self.radius, vec2(0.0, down), wide, -10.0, theme::black(dark * self.dim * self.alpha));
        }
        let pane = page.panel(&p, self.rect, self.radius, usual, self.alpha);
        self.outline(painter, &pane);
        self.under(painter, was);
        pane
    }

    /// What of its source is still seen under the window: all there is of a window that has no surface of its own (the
    /// head of a page).
    pub fn under(&self, painter: &Painter, was: Option<Color32>) {
        let Some(fly) = self.flight.0.as_ref().filter(|f| !f.waits) else { return };
        let p = painter.with_clip_rect(self.clip.intersect(painter.clip_rect()));
        let left = 1.0 - morph::smoothstep(0.0, 0.5, self.t);
        let ground = match &fly.source {
            Some(s) => s.ground.map(|g| Ground { rect: self.rect, radius: self.radius, ..g }),
            None => was.map(|fill| Ground { rect: self.rect, radius: self.radius, fill: fill.gamma_multiply(self.alpha), round: false }),
        };
        if let Some(g) = ground.filter(|g| left > 0.0 && g.fill != Color32::TRANSPARENT) {
            let fill = g.fill.gamma_multiply(left);
            if g.round {
                p.rect_filled(g.rect, theme::radius(g.radius), fill);
            } else {
                widgets::frame(&p, g.rect, g.radius, fill);
            }
        }
        self.left(painter, |s| &s.under);
    }

    /// The panel's outline, over what scrolls in it.
    pub fn outline(&self, painter: &Painter, pane: &Pane) {
        let mut p = painter.with_clip_rect(self.clip.intersect(painter.clip_rect()));
        p.multiply_opacity(self.alpha);
        pane.outline(&p, self.rect, theme::squircle(self.radius));
    }

    /// How much of what only the source has is seen.
    fn rest(&self) -> f32 {
        1.0 - morph::smoothstep(0.02, 0.32, self.t)
    }

    /// The window's content is drawn. What only the source has stays where it was, over the parts it lay over, and goes
    /// at once; it is there again as the window lands.
    pub fn finish(&self, painter: &Painter) {
        let Some(fly) = self.flight.0.as_deref().filter(|f| !f.waits) else { return };
        fly.carry(painter.ctx());
        if self.rest() <= 0.0 {
            return;
        }
        let Some(source) = &fly.source else { return };
        let by = fly.under * TSTransform::from_translation(fly.home);
        let met = fly.met.lock().unwrap_or_else(PoisonError::into_inner);
        for (_, part) in source.parts.iter().filter(|(n, _)| !met.contains(n)) {
            let mut p = painter.with_clip_rect((by * part.clip).intersect(painter.clip_rect()));
            p.multiply_opacity(self.rest() * part.alpha);
            put(&p, &part.drawn, part.rect, by * part.rect, false, 1.0, None);
        }
        drop(met);
        self.left(painter, |s| &s.over);
    }

    /// What only the source has, `of` it.
    fn left(&self, painter: &Painter, of: impl Fn(&Source) -> &[(Rect, Shape)]) {
        let Some(fly) = self.flight.0.as_deref().filter(|f| !f.waits && self.rest() > 0.0) else { return };
        let Some(source) = &fly.source else { return };
        let by = fly.under * TSTransform::from_translation(fly.home);
        let mut p = painter.clone();
        p.multiply_opacity(self.rest());
        for (clip, shape) in of(source) {
            add(&p.with_clip_rect((by * *clip).intersect(painter.clip_rect())), shape.clone(), by);
        }
    }
}

/// The [`Flight`] of the window drawn in `p`'s layer.
pub fn flight(p: &Painter) -> Flight {
    p.ctx().data(|d| d.get_temp::<Flight>(flight_id(p.layer_id()))).unwrap_or_default()
}

fn flight_id(layer: LayerId) -> Id {
    Id::unique(("orbiters-shared-flight", layer.id))
}

impl Flight {
    /// Until [`Flight::end`], what is drawn in `layer` finds it ([`flight`]).
    pub fn begin(&self, ctx: &Context, layer: LayerId) {
        if let Some(fly) = &self.0 {
            let first = next(ctx, layer);
            fly.content.lock().unwrap_or_else(PoisonError::into_inner).0 = Some((layer, first));
        }
        ctx.data_mut(|d| match &self.0 {
            Some(_) => {
                d.insert_temp(flight_id(layer), self.clone());
            }
            None => {
                d.remove_temp::<Flight>(flight_id(layer));
            }
        });
    }

    pub fn end(ctx: &Context, layer: LayerId) {
        ctx.data_mut(|d| {
            d.remove_temp::<Flight>(flight_id(layer));
        });
    }

    /// On its way now.
    pub fn is_flying(&self) -> bool {
        self.0.is_some()
    }

    /// Whether its source has the part `name`: the window's own is it, and does not come in by itself.
    pub fn carries(&self, name: &str) -> bool {
        self.of(name).is_some()
    }

    fn of(&self, name: &str) -> Option<(&Fly, &Part)> {
        let fly = self.0.as_deref()?;
        let part = fly.source.as_ref()?.parts.iter().find(|(n, _)| *n == name)?;
        Some((fly, &part.1))
    }

    /// [`Flight::of`], for a part drawn now.
    fn met(&self, name: &'static str) -> Option<(&Fly, &Part)> {
        let of = self.of(name)?;
        of.0.met.lock().unwrap_or_else(PoisonError::into_inner).push(name);
        Some(of)
    }

    /// The window's part `name`, drawn by `draw`, which says where. On its way it is drawn once, where it is now.
    pub fn part(&self, name: &'static str, p: &Painter, draw: impl FnOnce(&Painter) -> Rect) -> Rect {
        let Some((fly, from)) = self.met(name) else { return draw(p) };
        let (rect, shapes) = drawn_apart(p, draw);
        if fly.waits {
            return rect;
        }
        let to = Part { rect: rect.translate(-fly.shift), clip: fly.whole(p.clip_rect()), alpha: 1.0, drawn: Drawn::Shapes(shapes) };
        fly.draw(p, from, &to);
        rect
    }

    /// The window's part `name`: a picture that fills `rect`.
    pub fn picture(&self, name: &'static str, p: &Painter, rect: Rect, picture: Picture) {
        let Some((fly, from)) = self.met(name) else { return picture.paint(p, rect) };
        if fly.waits {
            return;
        }
        let to = Part { rect: rect.translate(-fly.shift), clip: fly.whole(p.clip_rect()), alpha: 1.0, drawn: Drawn::Picture(picture) };
        fly.draw(p, from, &to);
    }

    /// The window's part `name`: colour that fills `rect`.
    pub fn wash(&self, name: &'static str, p: &Painter, rect: Rect, wash: Wash) {
        let Some((fly, from)) = self.met(name) else { return wash.paint(p, rect) };
        if fly.waits {
            return;
        }
        let to = Part { rect: rect.translate(-fly.shift), clip: fly.whole(p.clip_rect()), alpha: 1.0, drawn: Drawn::Wash(wash) };
        fly.draw(p, from, &to);
    }

    /// [`widgets::text_truncated`] as the part `name`.
    pub fn text(&self, name: &'static str, p: &Painter, pos: Pos2, anchor: Align2, txt: &theme::Txt, max_width: f32) -> Rect {
        self.part(name, p, |p| widgets::text_truncated(p, pos, anchor, txt, max_width))
    }

    /// Where the window's part `name` is now, which lies at `rect` in it.
    pub fn at(&self, name: &str, rect: Rect) -> Rect {
        self.of(name).map_or(rect, |(fly, from)| fly.at(from.rect, rect.translate(-fly.shift)))
    }

    /// Where `rect` of the window is now that belongs to its part `name` (what lies around a picture goes with it), and
    /// how much larger or smaller.
    pub fn with(&self, name: &str, part: Rect, rect: Rect) -> Rect {
        let Some((fly, from)) = self.of(name) else { return rect };
        let now = fly.at(from.rect, part.translate(-fly.shift));
        onto(part, now, false) * rect
    }
}

impl Fly {
    /// The window past its place: all it shows but its parts goes with it, its words too.
    fn carry(&self, ctx: &Context) {
        if self.over == TSTransform::IDENTITY {
            return;
        }
        let content = self.content.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((layer, first)) = content.0 else { return };
        ctx.graphics_mut(|g| {
            let list = g.entry(layer);
            for i in (first.0..list.next_idx().0).filter(|i| !content.1.iter().any(|own| own.contains(i))) {
                list.mutate_shape(ShapeIdx(i), |s| {
                    s.clip_rect = self.over * s.clip_rect;
                    moved(s, self.over);
                });
            }
        });
    }

    /// Where a part is now that goes from `a` in the source to `b` in the window.
    fn at(&self, a: Rect, b: Rect) -> Rect {
        // (Past either end too: on the same progress as the outline, it goes past its place as that does.)
        lerp_rect(a.translate(self.home), b, self.t)
    }

    /// A clip of the window as it is now, as it is once open.
    fn whole(&self, clip: Rect) -> Rect {
        let side = |now: f32, edge: f32, fin: f32, shift: f32| if (now - edge).abs() < 3.0 { fin } else { now - shift };
        Rect::from_min_max(
            pos2(side(clip.left(), self.now.left(), self.fin.left(), self.shift.x), side(clip.top(), self.now.top(), self.fin.top(), self.shift.y)),
            pos2(side(clip.right(), self.now.right(), self.fin.right(), self.shift.x), side(clip.bottom(), self.now.bottom(), self.fin.bottom(), self.shift.y)),
        )
    }

    fn draw(&self, p: &Painter, from: &Part, to: &Part) {
        let k = self.t.clamp(0.0, 1.0);
        let now = self.at(from.rect, to.rect);
        // (What the window drew lies in it as it is now, not as it will be: taken off the way from there.)
        let drawn = to.rect.translate(self.shift);
        // (Past its place the window is larger, and so is what it shows.)
        let clip = lerp_rect(from.clip.translate(self.home), to.clip, self.t.max(0.0));
        let _own = Own::begins(self, p);
        let mut p = p.with_clip_rect(clip);
        p.set_opacity(lerp(from.alpha, to.alpha, k));
        match (&from.drawn, &to.drawn) {
            (Drawn::Picture(a), Drawn::Picture(b)) => {
                a.towards(b, k).paint(&p, now);
                // Another picture on the other side comes up over it, none of the two ever missing.
                if a.texture != b.texture {
                    let over = morph::smoothstep(0.3, HALF, k);
                    if k < HALF && over > 0.0 {
                        p.multiply_opacity(over);
                        Picture { texture: b.texture, size: b.size, fit: b.fit, ..a.towards(b, k) }.paint(&p, now);
                    }
                }
            }
            (Drawn::Wash(a), Drawn::Wash(b)) => a.towards(b, k, &p, now),
            (Drawn::Shapes(a), Drawn::Shapes(b)) if round(a) && round(b) && a.len() == b.len() => {
                let (by_a, by_b) = (onto(from.rect, now, false), onto(drawn, now, false));
                for (a, b) in a.iter().zip(b) {
                    let (Shape::Circle(a), Shape::Circle(b)) = (a, b) else { continue };
                    let stroke = |a: egui::Stroke, b: egui::Stroke| egui::Stroke::new(lerp(a.width * by_a.scaling, b.width * by_b.scaling, k), if a.width > 0.0 && b.width > 0.0 { theme::mix(a.color, b.color, k) } else if a.width > 0.0 { a.color } else { b.color });
                    p.add(egui::epaint::CircleShape {
                        center: (by_a * a.center).lerp(by_b * b.center, k),
                        radius: lerp(a.radius * by_a.scaling, b.radius * by_b.scaling, k),
                        fill: theme::mix(a.fill, b.fill, k),
                        stroke: stroke(a.stroke, b.stroke),
                    });
                }
            }
            (a, b) => {
                let (pa, pb) = (print(a), print(b));
                let ink = ink(a).zip(ink(b)).map(|(a, b)| theme::mix(a, b, k));
                let same = pa == pb;
                let words = lines(a) && lines(b);
                // The same on both sides: one of the two drawings, in the place, size and colour of now. Something else:
                // a picture comes up over the other, words follow each other.
                let (one, two) = if same && (!words || font(a) == font(b)) {
                    if k < HALF { (1.0, 0.0) } else { (0.0, 1.0) }
                } else if same && ink.is_some() {
                    // (Bolder on one side: its strokes grow, over the other's.)
                    (if k < 0.75 { 1.0 } else { 0.0 }, morph::smoothstep(0.25, 0.75, k))
                } else if words {
                    (1.0 - morph::smoothstep(0.25, 0.55, k), morph::smoothstep(0.45, 0.75, k))
                } else {
                    (if k < 0.62 { 1.0 } else { 0.0 }, morph::smoothstep(0.35, 0.62, k))
                };
                put(&p, a, from.rect, now, same && words, one, ink);
                put(&p, b, drawn, now, same && words, two, ink);
            }
        }
    }
}

/// `shape`, moved by `by`.
fn add(p: &Painter, shape: Shape, by: TSTransform) {
    let at = p.add(shape);
    p.ctx().graphics_mut(|g| g.entry(p.layer_id()).mutate_shape(at, |s| moved(s, by)));
}

/// Moves `s` by `by`; words once their letters lie on the pixels, so that they glide and do not tremble from pixel to pixel.
fn moved(s: &mut egui::epaint::ClippedShape, by: TSTransform) {
    match &mut s.shape {
        Shape::Noop => {}
        Shape::Text(_) => s.transform_after_tessellation = by * s.transform_after_tessellation,
        shape => shape.transform(by),
    }
}

/// `what` of a part that is `own` where it was drawn, now at `now`, `alpha` of it.
fn put(p: &Painter, what: &Drawn, own: Rect, now: Rect, by_width: bool, alpha: f32, ink: Option<Color32>) {
    if alpha <= 0.0 {
        return;
    }
    let mut p = p.clone();
    p.multiply_opacity(alpha);
    match what {
        Drawn::Picture(picture) => picture.paint(&p, now),
        Drawn::Wash(wash) => wash.paint(&p, now),
        Drawn::Shapes(shapes) => {
            let by = onto(own, now, by_width);
            let still = (by.scaling - 1.0).abs() < 1e-4 && by.translation.length() < 1e-2;
            for shape in shapes {
                let mut shape = shape.clone();
                if let (Shape::Text(text), Some(ink)) = (&mut shape, ink) {
                    text.override_text_color = Some(ink);
                }
                if still {
                    p.add(shape);
                } else {
                    add(&p, shape, by);
                }
            }
        }
    }
}

/// What draws `own` on `now`, never unequally: as high as it (as wide, the same words on both sides), from its left end.
fn onto(own: Rect, now: Rect, by_width: bool) -> TSTransform {
    let s = if by_width && own.width() > 1.0 { now.width() / own.width() } else { now.height() / own.height().max(0.001) };
    let s = if s.is_finite() && s > 0.0 { s } else { 1.0 };
    TSTransform::new(now.left_center().to_vec2() - own.left_center().to_vec2() * s, s)
}

/// The colour of a part that is one line of words.
fn ink(d: &Drawn) -> Option<Color32> {
    match d {
        Drawn::Shapes(shapes) => match shapes.as_slice() {
            [Shape::Text(t)] if t.galley.job.sections.len() == 1 => Some(t.override_text_color.or_else(|| t.galley.job.sections.first().map(|s| s.format.color).filter(|c| *c != Color32::PLACEHOLDER)).unwrap_or(t.fallback_color)),
            _ => None,
        },
        Drawn::Picture(_) | Drawn::Wash(_) => None,
    }
}

/// Words alone, of one colour or more.
fn lines(d: &Drawn) -> bool {
    matches!(d, Drawn::Shapes(shapes) if !shapes.is_empty() && shapes.iter().all(|s| matches!(s, Shape::Text(_))))
}

/// Dots and rings alone.
fn round(shapes: &[Shape]) -> bool {
    !shapes.is_empty() && shapes.iter().all(|s| matches!(s, Shape::Circle(_)))
}

/// What a line of words is written with, but its size.
fn font(d: &Drawn) -> Option<(egui::FontFamily, Option<usize>)> {
    let Drawn::Shapes(shapes) = d else { return None };
    let Some(Shape::Text(t)) = shapes.first() else { return None };
    let format = &t.galley.job.sections.first()?.format;
    let weight = [theme::weight::REGULAR, theme::weight::MEDIUM, theme::weight::SEMIBOLD, theme::weight::BOLD].iter().position(|w| crate::fonts::coords(format.font_id.size, *w) == format.coords);
    Some((format.font_id.family.clone(), weight))
}

/// Tells what a part shows, whatever its size and place: its words as they are cut, its picture, the kinds of its shapes.
fn print(d: &Drawn) -> u64 {
    fn of(s: &Shape, h: &mut std::collections::hash_map::DefaultHasher) {
        match s {
            Shape::Text(t) => (1u8, t.galley.job.text.as_str(), t.galley.elided, t.galley.rows.len()).hash(h),
            Shape::Mesh(m) => (2u8, m.texture_id).hash(h),
            Shape::Vec(list) => list.iter().for_each(|s| of(s, h)),
            Shape::Callback(c) => (3u8, Arc::as_ptr(&c.callback).cast::<()>()).hash(h),
            Shape::Noop => {}
            Shape::Circle(_) => 4u8.hash(h),
            _ => 5u8.hash(h),
        }
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    match d {
        Drawn::Shapes(shapes) => shapes.iter().for_each(|s| of(s, &mut h)),
        Drawn::Picture(p) => (2u8, p.texture).hash(&mut h),
        Drawn::Wash(_) => 6u8.hash(&mut h),
    }
    h.finish()
}

fn same_place(a: Rect, b: Rect) -> bool {
    (a.min - b.min).length() < 1.5 && (a.max - b.max).length() < 1.5
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// `a` at 0, `b` at 1; exactly them there.
fn lerp_rect(a: Rect, b: Rect, t: f32) -> Rect {
    if t == 0.0 {
        return a;
    }
    if t == 1.0 {
        return b;
    }
    // (A clip may be without end.)
    let l = |a: f32, b: f32| if a == b || !a.is_finite() || !b.is_finite() { if t < HALF { a } else { b } } else { lerp(a, b, t) };
    Rect::from_min_max(pos2(l(a.left(), b.left()), l(a.top(), b.top())), pos2(l(a.right(), b.right()), l(a.bottom(), b.bottom())))
}

#[cfg(test)]
#[path = "shared_tests.rs"]
mod tests;
