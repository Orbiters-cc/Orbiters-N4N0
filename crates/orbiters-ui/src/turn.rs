//! Cards that hang a little crooked: a card of a page is drawn as ever, then everything it painted is turned a few degrees about
//! its middle, and the pointer is turned back by as much before egui reads it. So the card is pressed, hovered and scrolled where
//! it is seen, and nothing inside it knows.
//!
//! Three calls. [`hang`]: how a card hangs now, said each frame by whoever turns it. [`card`]: around the drawing of each card that
//! may be turned. [`raw_input`]: on the window's input, before egui reads it. A card nobody turns any more goes straight by itself
//! ([`LET_GO`]), and one that is not drawn is forgotten: none can stay crooked. While nothing hangs, a card costs one look-up.
//!
//! What cannot turn is a paint callback (glass, 3D views): it is moved along and stays upright.

use crate::{anim, theme};
use egui::emath::Rot2;
use egui::epaint::{ClippedShape, Mesh, Shape, TessellationOptions, Tessellator, Vertex};
use egui::layers::ShapeIdx;
use egui::{pos2, vec2, Color32, Context, Event, Id, LayerId, Pos2, RawInput, Rect, Ui, Vec2, ViewportId};
use std::sync::Arc;

/// The most a card is turned, in degrees: more, and it no longer reads.
pub const MOST: f32 = 7.0;
/// Seconds a card takes to hang straight again when nobody turns it any more.
pub const LET_GO: f32 = 0.25;

/// How a card hangs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hang {
    /// Degrees about its middle, clockwise as seen.
    pub degrees: f32,
    /// How far it is out of its place, in points.
    pub push: Vec2,
    /// How much dust lies on it, 0 to 1.
    pub dust: f32,
    /// A glint on its way over it, from 0 to 1; none at either end.
    pub shine: f32,
}

impl Hang {
    pub const STRAIGHT: Self = Self { degrees: 0.0, push: Vec2::ZERO, dust: 0.0, shine: 0.0 };

    fn scaled(self, by: f32) -> Self {
        Self { degrees: self.degrees * by, push: self.push * by, dust: self.dust * by, shine: if by < 1.0 { 0.0 } else { self.shine } }
    }

    fn straight(self) -> bool {
        self.degrees.abs() < 0.02 && self.push.length() < 0.05
    }
    fn plain(self) -> bool {
        self.dust < 0.01 && (self.shine <= 0.0 || self.shine >= 1.0)
    }
}

/// A turn about a place, and a way.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Turn {
    about: Pos2,
    angle: f32,
    push: Vec2,
}

impl Turn {
    fn of(rect: Rect, hang: Hang) -> Self {
        Self { about: rect.center(), angle: hang.degrees.clamp(-MOST, MOST).to_radians(), push: hang.push }
    }

    /// Where a place of the straight card is seen.
    fn there(&self, p: Pos2) -> Pos2 {
        self.about + self.push + Rot2::from_angle(self.angle) * (p - self.about)
    }

    /// Which place of the straight card is seen here.
    fn back(&self, p: Pos2) -> Pos2 {
        self.about + Rot2::from_angle(-self.angle) * (p - self.about - self.push)
    }

    fn bounds(&self, r: Rect) -> Rect {
        Rect::from_points(&[r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].map(|p| self.there(p)))
    }
}

/// A card as it was drawn in the last pass.
#[derive(Clone, Copy, Debug)]
pub struct Card {
    pub key: Id,
    /// Where it lies when it hangs straight.
    pub rect: Rect,
    /// What of the page is seen.
    pub clip: Rect,
}

#[derive(Clone, Copy)]
struct Hung {
    key: Id,
    hang: Hang,
    /// The pass it was last turned in.
    asked: u64,
    /// Let go: when, and how it hung then.
    let_go: Option<(f64, Hang)>,
    /// How it was drawn last, on what, and in which pass.
    drawn: Option<(u64, LayerId, Card, Turn)>,
}

/// The pointer, while cards hang.
#[derive(Clone, Copy, Default)]
struct Hand {
    /// Where it really is.
    real: Option<Pos2>,
    /// Where egui was told it is.
    given: Option<Pos2>,
    /// A button is down since: on this card as it hung then, or on none. The card may move under a press; the press does not.
    held: Option<Option<Turn>>,
}

/// What a card painted, to be turned when the pass ends.
#[derive(Clone)]
struct Due {
    pass: u64,
    layer: LayerId,
    shapes: std::ops::Range<usize>,
    turn: Turn,
    page: Rect,
}

#[derive(Clone, Default)]
struct Wall {
    hung: Vec<Hung>,
    due: Vec<Due>,
    hand: Option<Hand>,
    /// Cards are asked for ([`cards`]) since this pass.
    looked: Option<u64>,
    seen: Vec<(u64, Card)>,
}

fn wall_id(viewport: ViewportId) -> Id {
    Id::unique(("orbiters-hanging-cards", viewport))
}

fn with<R>(ctx: &Context, f: impl FnOnce(&mut Wall) -> R) -> R {
    let id = wall_id(ctx.viewport_id());
    ctx.data_mut(|d| f(d.get_temp_mut_or_default::<Wall>(id)))
}

/// Has the card `key` hang so in the frame being drawn. Said again each frame; no longer said, the card goes straight.
pub fn hang(ctx: &Context, key: Id, hang: Hang) {
    let pass = ctx.cumulative_pass_nr();
    with(ctx, |w| match w.hung.iter_mut().find(|h| h.key == key) {
        Some(h) => (h.hang, h.asked, h.let_go) = (hang, pass, None),
        None if hang.straight() && hang.plain() => {}
        None => w.hung.push(Hung { key, hang, asked: pass, let_go: None, drawn: None }),
    });
}

/// Every card straight now (less motion asked for).
pub fn straighten(ctx: &Context) {
    with(ctx, |w| w.hung.iter_mut().for_each(|h| (h.hang, h.let_go) = (Hang::STRAIGHT, None)));
}

/// The cards of the page as the last pass drew them. They are listed from the first call on, for as long as it is asked each frame.
pub fn cards(ctx: &Context) -> Vec<Card> {
    let pass = ctx.cumulative_pass_nr();
    with(ctx, |w| {
        w.looked = Some(pass);
        w.seen.retain(|(p, _)| *p + 1 >= pass);
        let mut out: Vec<Card> = Vec::with_capacity(w.seen.len());
        for (_, card) in &w.seen {
            if !out.iter().any(|c| c.key == card.key) {
                out.push(*card);
            }
        }
        out
    })
}

/// Where the pointer really is: egui's own is turned with the card under it.
pub fn pointer(ctx: &Context) -> Option<Pos2> {
    match with(ctx, |w| w.hand) {
        Some(hand) => hand.real,
        None => ctx.pointer_latest_pos(),
    }
}

/// Draws a card of the page: `draw` as if it hung straight in `rect` (its corners those of `radius`), then turned as [`hang`] says.
pub fn card<R>(ui: &mut Ui, key: Id, rect: Rect, radius: f32, draw: impl FnOnce(&mut Ui) -> R) -> R {
    let ctx = ui.ctx().clone();
    let pass = ctx.cumulative_pass_nr();
    let seen = Card { key, rect, clip: ui.clip_rect() };
    let now = anim::time(&ctx);
    let hang = with(&ctx, |w| {
        if w.looked.is_some_and(|p| p + 2 >= pass) {
            w.seen.retain(|(p, c)| *p + 1 >= pass && !(*p == pass && c.key == key));
            w.seen.push((pass, seen));
        }
        let h = w.hung.iter_mut().find(|h| h.key == key)?;
        // Whoever turns it may be drawn after it: a pass late is still said.
        if h.asked + 1 < pass {
            let (since, from) = *h.let_go.get_or_insert((now, h.hang));
            let left = 1.0 - ((now - since) as f32 / LET_GO).clamp(0.0, 1.0);
            h.hang = from.scaled(left * left * (3.0 - 2.0 * left));
        }
        Some((h.hang, h.let_go.is_some()))
    });
    let Some((hang, going)) = hang else { return draw(ui) };
    // (A theme of cells or of drawn boxes has nothing crooked.)
    if hang.straight() && hang.plain() || crate::retro::on() {
        with(&ctx, |w| w.hung.retain(|h| h.key != key || !going));
        with(&ctx, |w| w.hung.iter_mut().filter(|h| h.key == key).for_each(|h| h.drawn = None));
        return draw(ui);
    }
    if going {
        ctx.request_repaint();
    }
    let turn = Turn::of(rect, hang);
    let layer = ui.layer_id();
    let next = || ctx.graphics_mut(|g| g.entry(layer).next_idx().0);
    // (Known before it is drawn: a page's head that blurs what passes under it waits for the turn, [`pending`].)
    with(&ctx, |w| w.due.push(Due { pass, layer, shapes: 0..0, turn, page: seen.clip }));
    let from = next();
    let out = draw(ui);
    lies_on(ui.painter(), rect, radius, hang);
    let to = next();
    with(&ctx, |w| {
        if let Some(d) = w.due.iter_mut().rev().find(|d| d.shapes.is_empty() && d.turn == turn) {
            d.shapes = from..to;
        }
        w.hung.iter_mut().filter(|h| h.key == key).for_each(|h| h.drawn = Some((pass, layer, seen, turn)));
    });
    out
}

/// The dust on a card, and the glint that runs over a clean one.
fn lies_on(p: &egui::Painter, rect: Rect, radius: f32, hang: Hang) {
    if hang.plain() {
        return;
    }
    let outline = crate::paint::squircle_points(rect, theme::squircle(radius));
    let ppp = p.ctx().pixels_per_point();
    let mut mesh = Mesh::default();
    if hang.dust >= 0.01 {
        let dust = hang.dust.min(1.0);
        let grey = |a: f32| theme::alpha(Color32::from_rgb(196, 190, 178), a * dust);
        // (More of it where it settles, at the top.)
        mesh = crate::paint::convex_mesh(&outline, |at| grey(0.20 - 0.11 * ((at.y - rect.top()) / rect.height().max(1.0))), 1.0 / ppp);
        // Specks, always the same ones, never at the very edge.
        let within = rect.shrink(radius * 0.35 + 2.0);
        let some = |i: u32| {
            let i = (i ^ (i >> 15) ^ 0x9e37).wrapping_mul(0x85eb_ca6b);
            let i = (i ^ (i >> 13)).wrapping_mul(0xc2b2_ae35);
            ((i ^ (i >> 16)) >> 8) as f32 / 16_777_216.0
        };
        for i in 0..(rect.area() / 420.0).clamp(20.0, 150.0) as u32 {
            let at = within.min + vec2(some(3 * i + 1), some(3 * i + 2).powf(1.3)) * within.size();
            let r = 0.5 + 0.9 * some(3 * i + 3);
            let c = grey(0.30 + 0.35 * some(3 * i + 5));
            let n = mesh.vertices.len() as u32;
            for (x, y) in [(-1.0, 0.0), (0.0, -1.0), (1.0, 0.0), (0.0, 1.0)] {
                mesh.colored_vertex(at + vec2(x, y) * r, c);
            }
            mesh.add_triangle(n, n + 1, n + 2);
            mesh.add_triangle(n, n + 2, n + 3);
        }
    }
    if hang.shine > 0.0 && hang.shine < 1.0 {
        // A slanted band, brightest in its middle.
        let (slant, wide) = (rect.height() * 0.35, (rect.width() * 0.16).clamp(18.0, 60.0));
        let x = egui::lerp(rect.left() - wide - slant..=rect.right() + wide, hang.shine);
        let light = theme::white(0.34 * (std::f32::consts::PI * hang.shine).sin());
        let mut band = Mesh::default();
        for (dx, c) in [(-wide, Color32::TRANSPARENT), (0.0, light), (wide, Color32::TRANSPARENT)] {
            band.colored_vertex(pos2(x + dx + slant, rect.top()), c);
            band.colored_vertex(pos2(x + dx, rect.bottom()), c);
        }
        for i in [0, 2] {
            band.add_triangle(i, i + 1, i + 2);
            band.add_triangle(i + 1, i + 2, i + 3);
        }
        mesh.append(crate::paint::clip_mesh_to_convex(&band, &outline));
    }
    p.add(Shape::mesh(mesh));
}

/// Something of this pass is still to be turned: who draws it a second time waits for that ([`crate::looks`]).
pub(crate) fn pending(ctx: &Context) -> bool {
    with(ctx, |w| !w.due.is_empty())
}

/// Turns what was painted for the cards that hang crooked: when the pass ends, once every surface has its look (a card of glass is
/// told by where it lies) and before anything copies the page.
pub(crate) fn finish(ctx: &Context) {
    let due = with(ctx, |w| std::mem::take(&mut w.due));
    if due.is_empty() {
        return;
    }
    let pass = ctx.cumulative_pass_nr();
    let ppp = ctx.pixels_per_point();
    let options = ctx.tessellation_options(|o| *o);
    ctx.graphics_mut(|g| {
        for d in due.into_iter().filter(|d| d.pass == pass) {
            let list = g.entry(d.layer);
            for i in d.shapes {
                list.mutate_shape(ShapeIdx(i), |s| turned(s, &d.turn, d.page, ppp, options));
            }
        }
    });
}

/// What egui sees of the pointer: on a card that hangs crooked, the place of the straight card that is seen there. Call it on the
/// window's input before egui reads it.
pub fn raw_input(ctx: &Context, raw: &mut RawInput) {
    let id = wall_id(raw.viewport_id);
    let pass = ctx.cumulative_pass_nr_for(raw.viewport_id);
    let Some((drawn, hand)) = ctx.data_mut(|d| {
        let w = d.get_temp_mut_or_default::<Wall>(id);
        if w.hung.is_empty() && w.hand.is_none() {
            return None;
        }
        // Not drawn in the last pass: the page was left, or it scrolled away.
        w.hung.retain(|h| h.asked + 2 >= pass || h.drawn.is_some_and(|(p, ..)| p + 2 >= pass));
        let drawn: Vec<(LayerId, Card, Turn)> = w.hung.iter().filter_map(|h| h.drawn).filter(|(p, ..)| *p + 2 >= pass).map(|(_, l, c, t)| (l, c, t)).collect();
        Some((drawn, w.hand))
    }) else {
        return;
    };
    let mut hand = hand.unwrap_or_else(|| {
        let at = ctx.input_for(raw.viewport_id, |i| i.pointer.latest_pos());
        // Down already: a press or a drag from before the cards were turned stays as it is.
        let down = ctx.input_for(raw.viewport_id, |i| i.pointer.any_down());
        Hand { real: at, given: at, held: down.then_some(None) }
    });
    let under = |p: Pos2| {
        let top = ctx.layer_id_at(p);
        drawn.iter().rev().filter(|(layer, card, _)| top.is_none_or(|t| t == *layer) && card.clip.contains(p)).find(|(_, card, turn)| card.rect.contains(turn.back(p))).map(|(.., turn)| *turn)
    };
    let seen = |p: Pos2, held: Option<Option<Turn>>| match held {
        Some(None) => p,
        Some(Some(turn)) => turn.back(p),
        None => match under(p) {
            Some(turn) => turn.back(p),
            None => drawn.iter().fold(p, |p, (_, card, _)| if card.clip.contains(p) { beside(card.rect, p) } else { p }),
        },
    };
    let mut events = Vec::with_capacity(raw.events.len() + 1);
    for mut e in std::mem::take(&mut raw.events) {
        match &mut e {
            Event::PointerMoved(p) => {
                hand.real = Some(*p);
                *p = seen(*p, hand.held);
                hand.given = Some(*p);
            }
            Event::PointerButton { pos, pressed, .. } => {
                hand.real = Some(*pos);
                if *pressed && hand.held.is_none() {
                    hand.held = Some(under(*pos));
                }
                *pos = seen(*pos, hand.held);
                hand.given = Some(*pos);
                if !*pressed {
                    hand.held = None;
                }
            }
            Event::PointerGone => (hand.real, hand.given) = (None, None),
            Event::WindowFocused(false) => hand.held = None,
            _ => {}
        }
        events.push(e);
    }
    // The card moved under a pointer that did not.
    if let Some(real) = hand.real {
        let p = seen(real, hand.held);
        if hand.given.is_none_or(|g| (g - p).length() > 0.01) {
            events.push(Event::PointerMoved(p));
            hand.given = Some(p);
        }
    }
    raw.events = events;
    let done = drawn.is_empty() && hand.held.is_none();
    ctx.data_mut(|d| {
        let w = d.get_temp_mut_or_default::<Wall>(id);
        w.hand = (!done || !w.hung.is_empty()).then_some(hand);
    });
}

/// A place the straight card would take but the crooked one does not cover: the nearest one just outside it.
fn beside(rect: Rect, p: Pos2) -> Pos2 {
    if !rect.contains(p) {
        return p;
    }
    let ways = [(p.x - rect.left(), vec2(-1.0, 0.0)), (rect.right() - p.x, vec2(1.0, 0.0)), (p.y - rect.top(), vec2(0.0, -1.0)), (rect.bottom() - p.y, vec2(0.0, 1.0))];
    let (far, way) = ways.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((0.0, Vec2::ZERO));
    p + way * (far + 0.5)
}

/// Turns one painted shape. `page`: what of the page is seen, which stays upright; a cut of the card's own turns with it.
fn turned(s: &mut ClippedShape, turn: &Turn, page: Rect, ppp: f32, options: TessellationOptions) {
    if matches!(s.shape, Shape::Noop) {
        return;
    }
    let mut own = s.clip_rect;
    let edge = 0.01;
    if own.left() <= page.left() + edge {
        own.min.x = f32::NEG_INFINITY;
    }
    if own.top() <= page.top() + edge {
        own.min.y = f32::NEG_INFINITY;
    }
    if own.right() >= page.right() - edge {
        own.max.x = f32::INFINITY;
    }
    if own.bottom() >= page.bottom() - edge {
        own.max.y = f32::INFINITY;
    }
    // A shape that is moved once it is cut into triangles is brought to its place first (a popup's opening; never inside a card so far).
    let after = s.transform_after_tessellation;
    if after != egui::emath::TSTransform::IDENTITY {
        s.shape.transform(after);
        s.transform_after_tessellation = egui::emath::TSTransform::IDENTITY;
    }
    if own != Rect::EVERYTHING {
        let bounds = s.shape.visual_bounding_rect();
        // What it cuts off nothing of, or no more than its soft edge, needs no cutting.
        if bounds.is_positive() && !own.expand(1.0).contains_rect(bounds) {
            if holds_text(&s.shape) {
                // Letters stay letters (their atlas may still grow in this frame); the cut stays upright, around the turned one.
                turn_shape(&mut s.shape, turn, ppp);
                s.clip_rect = turn.bounds(s.clip_rect.intersect(bounds.expand(1.0))).intersect(page);
                return;
            }
            if !matches!(s.shape, Shape::Callback(_)) {
                s.shape = cut(std::mem::replace(&mut s.shape, Shape::Noop), own, ppp, options);
            }
        }
    }
    s.clip_rect = page;
    // Letters are set on whole pixels, then moved by what is missing: they glide with the card instead of ticking along.
    if let Shape::Text(t) = &mut s.shape {
        let at = turn.there(round(t.pos, ppp));
        t.pos = round(at, ppp);
        t.angle += turn.angle;
        s.transform_after_tessellation = egui::emath::TSTransform::from_translation(at - t.pos);
        return;
    }
    turn_shape(&mut s.shape, turn, ppp);
}

fn round(p: Pos2, ppp: f32) -> Pos2 {
    pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp)
}

fn holds_text(s: &Shape) -> bool {
    match s {
        Shape::Text(_) => true,
        Shape::Vec(v) => v.iter().any(holds_text),
        _ => false,
    }
}

fn turn_shape(s: &mut Shape, turn: &Turn, ppp: f32) {
    match s {
        Shape::Noop => {}
        Shape::Vec(v) => v.iter_mut().for_each(|s| turn_shape(s, turn, ppp)),
        Shape::Circle(c) => c.center = turn.there(c.center),
        Shape::Ellipse(e) => {
            e.center = turn.there(e.center);
            e.angle += turn.angle;
        }
        Shape::LineSegment { points, .. } => points.iter_mut().for_each(|p| *p = turn.there(*p)),
        Shape::Path(p) => p.points.iter_mut().for_each(|p| *p = turn.there(*p)),
        Shape::Band(b) => {
            let angle = b.angle + turn.angle;
            // About where the turn leaves the place it turns round.
            let still = std::mem::replace(b, egui::epaint::BandShape::filled(Vec::new(), Color32::TRANSPARENT));
            *b = still.with_angle_and_pivot(angle, turn.about);
            b.transform(egui::emath::TSTransform::from_translation(turn.push));
        }
        Shape::Rect(r) => {
            // On whole pixels as it hangs straight, never again after: rounded in its turned place, it would tick along as it swings.
            if r.round_to_pixels.unwrap_or(true) && r.angle == 0.0 {
                r.rect = Rect::from_min_max(round(r.rect.min, ppp), round(r.rect.max, ppp));
            }
            r.round_to_pixels = Some(false);
            r.rect = Rect::from_center_size(turn.there(r.rect.center()), r.rect.size());
            r.angle += turn.angle;
        }
        Shape::Text(t) => {
            t.pos = turn.there(t.pos);
            t.angle += turn.angle;
        }
        Shape::Mesh(m) => Arc::make_mut(m).vertices.iter_mut().for_each(|v| v.pos = turn.there(v.pos)),
        Shape::QuadraticBezier(b) => b.points.iter_mut().for_each(|p| *p = turn.there(*p)),
        Shape::CubicBezier(b) => b.points.iter_mut().for_each(|p| *p = turn.there(*p)),
        Shape::Callback(c) => c.rect = Rect::from_center_size(turn.there(c.rect.center()), c.rect.size()),
    }
}

/// A shape without letters as triangles, cut to `own`.
fn cut(s: Shape, own: Rect, ppp: f32, options: TessellationOptions) -> Shape {
    if let Shape::Vec(v) = s {
        return Shape::Vec(v.into_iter().map(|s| cut(s, own, ppp, options)).collect());
    }
    let mut whole = Mesh::with_texture(s.texture_id());
    // Discs ready drawn sit in the letters' atlas, which may still grow in this frame.
    Tessellator::new(ppp, TessellationOptions { prerasterized_discs: false, coarse_tessellation_culling: false, ..options }, [1, 1], Vec::new()).tessellate_shape(s, &mut whole);
    let mut out = Mesh::with_texture(whole.texture_id);
    // Half a pixel on either side of the cut it fades, as a slanted edge must; where a side is reached and where it is left behind.
    let soft = 0.5 / ppp;
    let sides: [fn(Rect, Pos2) -> f32; 4] = [|r, p| p.x - r.min.x, |r, p| p.y - r.min.y, |r, p| r.max.x - p.x, |r, p| r.max.y - p.y];
    let covered = |p: Pos2| sides.iter().fold(1.0f32, |k, inside| k.min((inside(own, p) + soft) / (2.0 * soft))).clamp(0.0, 1.0);
    let (mut parts, mut next): (Vec<Vec<Vertex>>, Vec<Vec<Vertex>>) = (Vec::new(), Vec::new());
    for t in whole.indices.as_chunks::<3>().0 {
        parts.clear();
        parts.push(t.iter().map(|&i| whole.vertices[i as usize]).collect());
        for inside in sides {
            for part in parts.drain(..) {
                let (seen, _) = split(&part, |p| inside(own, p) + soft);
                let (all, some) = split(&seen, |p| inside(own, p) - soft);
                next.extend([all, some].into_iter().filter(|p| p.len() > 2));
            }
            std::mem::swap(&mut parts, &mut next);
        }
        for part in &parts {
            let first = out.vertices.len() as u32;
            out.vertices.extend(part.iter().map(|v| Vertex { color: v.color.gamma_multiply(covered(v.pos)), ..*v }));
            for i in 1..part.len() as u32 - 1 {
                out.add_triangle(first, first + i, first + i + 1);
            }
        }
    }
    Shape::mesh(out)
}

/// A convex outline parted where `far` is 0: what of it is on the side of more, and the rest.
fn split(part: &[Vertex], far: impl Fn(Pos2) -> f32) -> (Vec<Vertex>, Vec<Vertex>) {
    let (mut more, mut less) = (Vec::with_capacity(part.len() + 1), Vec::with_capacity(part.len() + 1));
    for (i, a) in part.iter().enumerate() {
        let b = &part[(i + 1) % part.len()];
        let (da, db) = (far(a.pos), far(b.pos));
        if da >= 0.0 { &mut more } else { &mut less }.push(*a);
        if (da >= 0.0) != (db >= 0.0) {
            let k = da / (da - db);
            let v = Vertex { pos: a.pos.lerp(b.pos, k), uv: a.uv.lerp(b.uv, k), color: a.color.lerp_to_gamma(b.color, k) };
            more.push(v);
            less.push(v);
        }
    }
    (more, less)
}

#[cfg(test)]
#[path = "turn_tests.rs"]
mod tests;
