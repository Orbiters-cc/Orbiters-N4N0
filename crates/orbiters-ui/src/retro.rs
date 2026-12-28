//! The retro theme of the desktop's window (Settings, Appearance; batch 1247): the machine N4N0's retro menu is
//! (`overlay/menu_retro.rs`, `overlay/orbit/retro.rs`), at the size of a desk. What the rules are and why:
//! `docs/appearance.md`, Retro. In short: one colour on nearly black, letters of one width, lines with cut corners round what can be
//! pressed, no shadow, no glass, no gradient; and as colour is left with nothing to say, form says it.
//!
//! How a page becomes it, without knowing:
//!
//! - its colours are [`tokens`], every one of them on the one colour's ramp;
//! - the shared controls ([`crate::widgets`]) have a drawing of their own here and there ([`on`]), and put their words in
//!   capitals ([`caps`]) before they are laid out;
//! - what a page draws by itself is gone over when its pass ends ([`finish`], from [`crate::looks`]): every colour that is
//!   not on the ramp is put there, what stood out by colour is given a form (a warning is dashed, a danger is taped), a
//!   round thing is cut, a shadow goes, and words on something bright are dark;
//! - pictures are put in the one colour by the painter (`egui_wgpu::mono`), unless they keep their own.
//!
//! Nothing here asks for a frame, and nothing here runs without the theme.

use crate::look::{lightened, Oklch, Tokens, AA};
use crate::{looks, paint, theme};
use egui::epaint::{CircleShape, ColorMode, PathShape, RectShape, TextShape};
use egui::{pos2, vec2, Color32, Context, LayerId, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, TextureId, Vec2};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;

/// Whether what is drawn now is drawn in the retro theme.
pub fn on() -> bool {
    matches!(looks::now().theme, looks::Theme::Retro { .. })
}

/// Words of a control or a heading: in capitals. Never what a person wrote or is called, nor a sentence.
pub fn caps(text: &str) -> Cow<'_, str> {
    if on() && text.chars().any(char::is_lowercase) {
        Cow::Owned(text.to_uppercase())
    } else {
        Cow::Borrowed(text)
    }
}

// The ramp's steps, as OKLCH lightness of N4N0's green (`menu_retro.rs`): of another colour they are where its own lightness
// puts them ([`Ramp::light`]).
const GROUND: f32 = 0.131;
const PANEL: f32 = 0.180;
const GRID: f32 = 0.264;
/// Lines round what lies there and is not pressed.
const EDGE: f32 = 0.37;
const DIM: f32 = 0.439;
const QUIET: f32 = 0.691;
const LINE: f32 = 0.804;
const TEXT: f32 = 0.904;
const HOT: f32 = 0.952;

/// Lightness and chroma of N4N0's own steps.
const STEPS: [(f32, f32); 10] = [(0.0, 0.0), (GROUND, 0.024), (0.188, 0.037), (GRID, 0.053), (DIM, 0.105), (QUIET, 0.173), (LINE, 0.216), (TEXT, 0.169), (HOT, 0.077), (1.0, 0.0)];

/// The one colour from black to white.
#[derive(Clone, Copy, Debug)]
struct Ramp {
    hue: f32,
    /// Its chroma against N4N0's green's.
    strength: f32,
    /// How light its line is.
    line: f32,
}

impl Ramp {
    fn of(color: Color32) -> Ramp {
        let k = Oklch::of(color.to_opaque());
        let mut ramp = Ramp { hue: k.h, strength: if k.c < 0.004 { 0.0 } else { k.c / 0.216 }, line: k.l.min(0.90) };
        // A colour too dark to be read as a line is lifted, in its own hue, just until it can be.
        let ground = ramp.at(0.245);
        ramp.line = Oklch::of(lightened(Oklch { l: ramp.line, c: k.c, h: k.h }.color(), ground, AA)).l.min(0.90);
        // Beside the very red of a danger it would be taken for one ([`Seen`]): a shade off, which nobody sees.
        for _ in 0..4 {
            if [theme::DANGER, theme::REC, theme::WARN].iter().any(|m| [QUIET, LINE, TEXT].iter().any(|s| apart(ramp.at(*s), *m) < 14)) {
                ramp.hue += 3.0;
            }
        }
        ramp
    }

    fn light(&self, step: f32) -> f32 {
        let s = step.clamp(0.0, 1.0);
        if s <= DIM {
            s
        } else if s <= LINE {
            DIM + (s - DIM) / (LINE - DIM) * (self.line - DIM)
        } else {
            self.line + (s - LINE) / (1.0 - LINE) * (1.0 - self.line)
        }
    }

    fn at(&self, step: f32) -> Color32 {
        let i = STEPS.iter().position(|(l, _)| *l >= step).unwrap_or(STEPS.len() - 1).max(1);
        let ((l0, c0), (l1, c1)) = (STEPS[i - 1], STEPS[i]);
        let c = c0 + (c1 - c0) * ((step - l0) / (l1 - l0)).clamp(0.0, 1.0);
        Oklch { l: self.light(step), c: c * self.strength, h: self.hue }.color()
    }

    /// The step whose lightness is `l`.
    fn step(&self, l: f32) -> f32 {
        if l <= DIM {
            l
        } else if l <= self.line {
            DIM + (l - DIM) / (self.line - DIM).max(1e-3) * (LINE - DIM)
        } else {
            LINE + (l - self.line) / (1.0 - self.line).max(1e-3) * (1.0 - LINE)
        }
    }
}

/// How far apart two opaque colours are: the channel that differs most.
fn apart(a: Color32, b: Color32) -> i32 {
    let d = |x: u8, y: u8| (i32::from(x) - i32::from(y)).abs();
    d(a.r(), b.r()).max(d(a.g(), b.g())).max(d(a.b(), b.b()))
}

/// Everything the theme draws with, from the one colour. Words are at AA on every surface, as in the usual looks.
pub fn tokens(color: Color32) -> Tokens {
    let r = Ramp::of(color);
    let ink_750 = r.at(0.245);
    let ink_700 = r.at(0.285);
    let quiet = lightened(r.at(QUIET), ink_750, AA);
    let line = lightened(r.at(LINE), ink_750, AA);
    Tokens {
        ink_950: r.at(GROUND),
        ink_900: r.at(0.150),
        ink_850: r.at(PANEL),
        ink_800: r.at(0.205),
        ink_750,
        ink_700,
        ink_600: r.at(0.345),
        fg: r.at(TEXT),
        fg_2: lightened(r.at(0.80), ink_700, AA),
        fg_3: quiet,
        fg_4: r.at(0.52),
        accent: line,
        accent_hover: r.at(0.93),
        on_accent: r.at(GROUND),
        mark: r.at(TEXT),
        selection: r.at(0.62),
        caret: r.at(HOT),
    }
}

/// What lies under the one chosen among several: `usual`, the look's own faint tint, and here the lit block (its words are made
/// dark where the pass ends). `amount` is how far it is chosen, 0 to 1.
pub fn chosen(usual: Color32, amount: f32) -> Color32 {
    if on() && amount > 0.0 {
        crate::theme::mix(usual, crate::theme::accent(), amount.min(1.0))
    } else {
        usual
    }
}

/// The size for words of `size` that are `wide` where there is `room`: in Retro and ASCII, whose letters are wider than the look's own, a
/// little smaller rather than cut.
pub fn fit(size: f32, wide: f32, room: f32) -> f32 {
    if (on() || crate::cells::art() == Some(looks::Art::Ascii)) && wide > room {
        ((size * room / wide * 2.0).floor() * 0.5).clamp(size.min(10.0), size)
    } else {
        size
    }
}

/// A colour that says what something is (a brand, a paid badge, a note), not how it is: beside a warning's or a danger's own it
/// would be drawn as one.
pub fn kind(c: Color32) -> Color32 {
    if on() {
        theme::accent()
    } else {
        c
    }
}

thread_local! {
    static ROUND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Draws a face in `f`; it stays round when `framed`: the frame people wear round theirs in VRChat is a ring.
pub fn face<R>(framed: bool, f: impl FnOnce() -> R) -> R {
    let before = ROUND.with(|r| r.replace(framed));
    let out = f();
    ROUND.with(|r| r.set(before));
    out
}

/// Whether what is round becomes a cut square here.
pub(crate) fn cuts_round() -> bool {
    on() && cuts_faces()
}

/// Whether a face may be given another outline: not inside a round frame of its own ([`face`]).
pub(crate) fn cuts_faces() -> bool {
    !ROUND.with(|r| r.get())
}

/// What stands for a colour of the theme that is no token.
pub fn hot() -> Color32 {
    theme::caret()
}

/// The line round what lies there.
pub fn edge() -> Color32 {
    ramp_now().at(EDGE)
}

pub fn dim() -> Color32 {
    ramp_now().at(DIM)
}

fn ramp_now() -> Ramp {
    let looks::Theme::Retro { color, .. } = looks::now().theme else { return Ramp::of(theme::accent()) };
    seen_by(color, |all| all.ramp)
}

/// What a colour said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    /// Nothing: a surface, a word.
    None,
    Ok,
    Warn,
    Danger,
    Rec,
    /// Of a kind of its own (information, a category).
    Kind,
}

/// A colour a page drew with, on the ramp.
#[derive(Clone, Copy, Debug)]
struct Seen {
    to: Color32,
    /// What it meant, being one of the theme's own ([`theme::DANGER`]…).
    sign: Sign,
    /// The same, or what its hue says (VRChat's own statuses): for a dot, which says nothing else.
    dot: Sign,
    step: f32,
}

const KNOWN: usize = 1024;

/// The colours seen so far: a page has a few dozen, and they are asked for with every vertex.
struct All {
    color: Color32,
    ramp: Ramp,
    tokens: Tokens,
    known: Vec<Option<(Color32, Seen)>>,
}

impl All {
    fn of(color: Color32) -> Self {
        Self { color, ramp: Ramp::of(color), tokens: tokens(color), known: vec![None; KNOWN] }
    }

    fn see(&mut self, c: Color32) -> Seen {
        let k = u32::from_ne_bytes(c.to_array()).wrapping_mul(0x9e37_79b1) as usize >> 7 & (KNOWN - 1);
        match self.known[k] {
            Some((of, seen)) if of == c => seen,
            _ => {
                let seen = self.work_out(c);
                self.known[k] = Some((c, seen));
                seen
            }
        }
    }

    fn work_out(&self, c: Color32) -> Seen {
        let a = c.a();
        if a == 0 {
            // (Light added to what is there, a glow: there is none here.)
            return Seen { to: Color32::TRANSPARENT, sign: Sign::None, dot: Sign::None, step: 0.0 };
        }
        let plain = |v: u8| ((f32::from(v) * 255.0 / f32::from(a)).round()).min(255.0) as u8;
        let whole = Color32::from_rgb(plain(c.r()), plain(c.g()), plain(c.b()));
        let k = Oklch::of(whole);
        // A faint colour is known by few bits.
        let off = 3 + 140 / i32::from(a);
        let step = self.ramp.step(k.l);
        let t = &self.tokens;
        // The nearest of the theme's own colours, looked for near its step too: what is lost of a faint colour moves the step, and a
        // light yellow's steps lie close together with a blue that differs a lot from one to the next.
        let near = (-12..=12).map(|i| apart(whole, self.ramp.at(step + i as f32 * 0.0025)) - 1).chain([t.fg_2, t.fg_3, t.accent].map(|v| apart(whole, v))).min().unwrap_or(255);
        // What means something is told from it by which is nearer (amber's steps pass close to a warning).
        let (far, meant) = [(theme::DANGER, Sign::Danger), (theme::WARN, Sign::Warn), (theme::REC, Sign::Rec)].map(|(m, sign)| (apart(whole, m), sign)).into_iter().min_by_key(|m| m.0).unwrap_or((255, Sign::None));
        let on_ramp = near <= off && near < far;
        let sign = if on_ramp {
            Sign::None
        } else if far <= off {
            meant
        } else if apart(whole, theme::OK) <= off {
            Sign::Ok
        } else {
            Sign::None
        };
        // White has no hue, and the pages draw boxes, lines and words with a little or much of it: the theme's light instead.
        if self.ramp.strength > 0.05 && k.c < 0.012 && k.l > 0.97 {
            let to = if a > 200 { self.ramp.at(HOT) } else { self.ramp.at(LINE).gamma_multiply((f32::from(a) / 255.0 * 1.15).min(1.0)) };
            return Seen { to, sign: Sign::None, dot: Sign::None, step: 1.0 };
        }
        let vivid = k.c > 0.08 && k.l > 0.45;
        let dot = match sign {
            Sign::None if !on_ramp && vivid => match k.h {
                h if !(40.0..345.0).contains(&h) => Sign::Danger,
                h if h < 112.0 => Sign::Warn,
                h if h < 175.0 => Sign::Ok,
                _ => Sign::Kind,
            },
            s => s,
        };
        if on_ramp {
            return Seen { to: c, sign, dot, step };
        }
        let step = if vivid || dot != Sign::None { LINE } else { step.min(HOT) };
        Seen { to: self.ramp.at(step).gamma_multiply(f32::from(a) / 255.0), sign, dot, step }
    }
}

thread_local! {
    static ALL: RefCell<Option<All>> = const { RefCell::new(None) };
    static KEPT: RefCell<Vec<(LayerId, Rect)>> = const { RefCell::new(Vec::new()) };
    static TOLD: RefCell<Vec<LayerId>> = const { RefCell::new(Vec::new()) };
}

/// A layer egui will not name ([`crate::front::painter`]) is drawn on in this pass.
pub(crate) fn told(layer: LayerId) {
    if looks::boxed() {
        TOLD.with(|t| t.borrow_mut().push(layer));
    }
}

fn seen_by<R>(color: Color32, f: impl FnOnce(&mut All) -> R) -> R {
    ALL.with(|all| {
        let mut all = all.borrow_mut();
        if all.as_ref().is_none_or(|a| a.color != color) {
            *all = Some(All::of(color));
        }
        f(all.as_mut().expect("made above"))
    })
}

/// What is seen inside `rect` in this pass keeps its colours, pictures too (and in the themes of [`crate::cells`] its corners): a colour the person is choosing, a picture being made.
pub fn keep(painter: &Painter, rect: Rect) {
    if looks::boxed() {
        KEPT.with(|k| k.borrow_mut().push((painter.layer_id(), rect.expand(1.5))));
    }
}

/// How much is cut off a corner of `radius` (as for a quarter circle) in a shape whose shorter side is `side`.
pub(crate) fn cut(radius: f32, side: f32) -> f32 {
    (radius * 0.5).min(side * 0.28).clamp(0.0, 9.0).round()
}

/// `rect` with its corners cut.
pub fn cut_points(rect: Rect, cuts: [f32; 4]) -> Vec<Pos2> {
    let [nw, ne, se, sw] = cuts;
    let (l, r, t, b) = (rect.left(), rect.right(), rect.top(), rect.bottom());
    let mut points = Vec::with_capacity(8);
    for (cut, square, first, last) in [
        (nw, rect.left_top(), pos2(l, t + nw), pos2(l + nw, t)),
        (ne, rect.right_top(), pos2(r - ne, t), pos2(r, t + ne)),
        (se, rect.right_bottom(), pos2(r, b - se), pos2(r - se, b)),
        (sw, rect.left_bottom(), pos2(l + sw, b), pos2(l, b - sw)),
    ] {
        if cut < 0.5 {
            points.push(square);
        } else {
            points.extend([first, last]);
        }
    }
    points
}

/// Lines are whole pixels, about `width` points.
fn whole(width: f32, ppp: f32) -> f32 {
    (width * ppp).round().max(1.0) / ppp
}

fn snapped(rect: Rect, ppp: f32) -> Rect {
    let s = |v: f32| (v * ppp).round() / ppp;
    Rect::from_min_max(pos2(s(rect.min.x), s(rect.min.y)), pos2(s(rect.max.x), s(rect.max.y)))
}

/// A box with cut corners: its fill, and a line along its inside.
pub fn box_shape(rect: Rect, cuts: [f32; 4], fill: Color32, stroke: Stroke, ppp: f32) -> Shape {
    let rect = snapped(rect, ppp);
    let width = if stroke.width > 0.0 { whole(stroke.width, ppp) } else { 0.0 };
    let inner = rect.shrink(width * 0.5);
    let points = cut_points(inner, cuts);
    Shape::Path(PathShape { points, closed: true, fill, stroke: if width > 0.0 { Stroke::new(width, stroke.color).into() } else { egui::epaint::PathStroke::NONE } })
}

/// The way round the cut square a ring of `radius` is drawn as, from the middle of its top back to it, and how long it is.
fn way_round(painter: &Painter, center: Pos2, radius: f32, width: f32) -> (Vec<Pos2>, f32) {
    let rect = snapped(Rect::from_center_size(center, Vec2::splat(radius * 2.0 + width)), painter.ctx().pixels_per_point()).shrink(width * 0.5);
    let cut = round_cut(radius);
    let mut points = cut_points(rect, [cut; 4]);
    points.rotate_left(usize::from(cut >= 0.5) + 1);
    points.insert(0, rect.center_top());
    points.push(rect.center_top());
    let long = points.windows(2).map(|p| p[0].distance(p[1])).sum();
    (points, long)
}

/// `share` of the way along `points`, which are `long`.
fn on_way(points: &[Pos2], long: f32, share: f32) -> Pos2 {
    let mut left = share.rem_euclid(1.0) * long;
    for p in points.windows(2) {
        let side = p[0].distance(p[1]);
        if left <= side {
            return p[0].lerp(p[1], left / side.max(1e-3));
        }
        left -= side;
    }
    points.last().copied().unwrap_or_default()
}

/// Where what goes round a ring of `radius` is at `angle`: on the cut square the ring is here.
pub(crate) fn on_ring(painter: &Painter, center: Pos2, radius: f32, angle: f32) -> Pos2 {
    let (points, long) = way_round(painter, center, radius, whole(1.0, painter.ctx().pixels_per_point()));
    on_way(&points, long, (angle + std::f32::consts::FRAC_PI_2) / std::f32::consts::TAU)
}

/// [`crate::paint::dashed_circle`] along the cut square a ring is here.
pub(crate) fn dashed_ring(painter: &Painter, center: Pos2, radius: f32, [dash, gap]: [f32; 2], stroke: Stroke, rotation: f32) {
    let (points, long) = way_round(painter, center, radius, whole(stroke.width, painter.ctx().pixels_per_point()));
    // Whole dashes, so that none is cut where the way closes.
    let count = (long / (dash + gap).max(1.0)).round().clamp(1.0, 4096.0);
    let from = rotation / std::f32::consts::TAU;
    painter.extend((0..count as usize).map(|i| {
        let at = |of: f32| on_way(&points, long, from + of / count);
        Shape::line_segment([at(i as f32), at(i as f32 + dash / (dash + gap))], stroke)
    }));
}

/// An arc's part of the cut square its ring is drawn as: from the angle `start` (0 at the right, clockwise) over `sweep`.
pub(crate) fn along_box(painter: &Painter, center: Pos2, radius: f32, start: f32, sweep: f32, stroke: Stroke) {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let width = whole(stroke.width, painter.ctx().pixels_per_point());
    let (points, whole_way) = way_round(painter, center, radius, width);
    let (from, long) = if sweep < 0.0 { (start + sweep, -sweep) } else { (start, sweep) };
    let from = ((from + FRAC_PI_2) / TAU).rem_euclid(1.0) * whole_way;
    let to = from + (long / TAU).min(1.0) * whole_way;
    // (Twice round: a part may pass the start.)
    let mut line: Vec<Pos2> = Vec::new();
    let mut at = 0.0;
    for p in points.windows(2).chain(points.windows(2)) {
        let side = p[0].distance(p[1]);
        let (a, b) = ((from - at) / side.max(1e-3), (to - at) / side.max(1e-3));
        if b > 0.0 && a < 1.0 {
            if line.is_empty() {
                line.push(p[0].lerp(p[1], a.max(0.0)));
            }
            line.push(p[0].lerp(p[1], b.min(1.0)));
        }
        at += side;
    }
    painter.add(Shape::line(line, Stroke::new(width, stroke.color)));
}

/// [`box_shape`], drawn.
pub fn cut_box(painter: &Painter, rect: Rect, cut: f32, fill: Color32, stroke: Stroke) {
    painter.add(box_shape(rect, [cut; 4], fill, stroke, painter.ctx().pixels_per_point()));
}

/// A colour of a page's own, as this theme has it: for a picture that is drawn in a colour (a logo made for one).
pub fn mapped(c: Color32) -> Color32 {
    match looks::now().theme {
        looks::Theme::Retro { color, .. } => seen_by(color, |all| all.see(c).to),
        looks::Theme::Normal | looks::Theme::Cells(_) => c,
    }
}

/// A window over the page: its double line, as N4N0's own screen has round it (a small one has one).
pub fn window(painter: &Painter, rect: Rect, radius: f32, fill: Color32) {
    window_line(painter, rect, radius, fill, f32::from(fill.a()) / 255.0);
}

/// The line of a window again, over a picture that goes up to its edge. Nothing in the usual looks.
pub fn over_window(painter: &Painter, rect: Rect, radius: f32) {
    if on() {
        window_line(painter, rect, radius, Color32::TRANSPARENT, 1.0);
    }
}

/// The outline a card of `radius` has here, for a picture that lies in the whole of it; `None` in the usual looks.
pub fn card_outline(rect: Rect, radius: f32) -> Option<Vec<Pos2>> {
    on().then(|| cut_points(rect, [cut(radius, rect.width().min(rect.height())); 4]))
}

/// The line of a card again, over a picture that lies in the whole of it. Nothing in the usual looks.
pub fn over_card(painter: &Painter, rect: Rect, radius: f32) {
    if on() {
        cut_box(painter, rect, cut(radius, rect.width().min(rect.height())), Color32::TRANSPARENT, Stroke::new(1.0, edge()));
    }
}

fn window_line(painter: &Painter, rect: Rect, radius: f32, fill: Color32, opacity: f32) {
    let c = cut(radius, rect.width().min(rect.height()));
    let line = theme::alpha(theme::accent(), 0.85 * opacity);
    cut_box(painter, rect, c, fill, Stroke::new(1.0, line));
    if rect.height() > 90.0 && rect.width() > 120.0 {
        cut_box(painter, rect.shrink(4.0), (c - 1.5).max(0.0), Color32::TRANSPARENT, Stroke::new(1.0, theme::alpha(edge(), opacity)));
    }
}

/// Corners of a rectangle, `arm` long.
pub fn brackets(painter: &Painter, rect: Rect, arm: f32, stroke: Stroke) {
    let ppp = painter.ctx().pixels_per_point();
    let width = whole(stroke.width, ppp);
    let r = snapped(rect, ppp).shrink(width * 0.5);
    let stroke = Stroke::new(width, stroke.color);
    for (corner, x, y) in [(r.left_top(), 1.0, 1.0), (r.right_top(), -1.0, 1.0), (r.right_bottom(), -1.0, -1.0), (r.left_bottom(), 1.0, -1.0)] {
        painter.add(Shape::line(vec![corner + vec2(arm * x, 0.0), corner, corner + vec2(0.0, arm * y)], stroke));
    }
}

/// Slanted stripes over `rect`: the tape round what is dangerous.
pub fn tape(rect: Rect, stripe: f32, step: f32, color: Color32) -> Shape {
    let mut mesh = Mesh::default();
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    let along = |p: Pos2| (p.x - rect.left()) + (rect.bottom() - p.y);
    let end = rect.width() + rect.height();
    let mut at = 0.0;
    while at < end && mesh.vertices.len() < 4096 {
        let piece = paint::clip_half(&paint::clip_half(&corners, |p| along(p) - at), |p| at + stripe - along(p));
        if piece.len() >= 3 {
            let first = mesh.vertices.len() as u32;
            piece.iter().for_each(|p| mesh.colored_vertex(*p, color));
            (1..piece.len() as u32 - 1).for_each(|i| mesh.add_triangle(first, first + i, first + i + 1));
        }
        at += step;
    }
    Shape::mesh(mesh)
}

/// What a dot of a colour is without one: full when all is well, a triangle for a warning, a cross for what is wrong or not to be
/// disturbed, a diamond for the rest; hollow when it is off.
pub fn sign(center: Pos2, r: f32, sign: Sign, color: Color32) -> Shape {
    let r = r.max(3.0);
    let poly = |points: Vec<Pos2>| Shape::convex_polygon(points, color, Stroke::NONE);
    match sign {
        Sign::Ok => Shape::rect_filled(Rect::from_center_size(center, Vec2::splat(r * 1.7)), 0.0, color),
        Sign::Warn => poly(vec![center + vec2(0.0, -r * 1.1), center + vec2(r * 1.2, r * 0.95), center + vec2(-r * 1.2, r * 0.95)]),
        Sign::Danger => {
            let (d, w) = (r * 0.85, Stroke::new((r * 0.55).max(1.6), color));
            Shape::Vec(vec![Shape::line_segment([center - vec2(d, d), center + vec2(d, d)], w), Shape::line_segment([center + vec2(-d, d), center + vec2(d, -d)], w)])
        }
        Sign::Rec => Shape::circle_filled(center, r, color),
        Sign::Kind => poly(vec![center + vec2(0.0, -r * 1.2), center + vec2(r * 1.2, 0.0), center + vec2(0.0, r * 1.2), center + vec2(-r * 1.2, 0.0)]),
        Sign::None => Shape::rect_stroke(Rect::from_center_size(center, Vec2::splat(r * 1.6)), 0.0, Stroke::new(1.5, color), StrokeKind::Inside),
    }
}

/// A button's box; the colour of its words.
pub(crate) fn button(p: &Painter, r: Rect, variant: crate::widgets::Variant, hover: f32, press: f32) -> Color32 {
    use crate::widgets::Variant;
    let radius = theme::radius(r.height() * 0.5);
    let lined = |fill: Color32, line: Color32| {
        p.rect(r, radius, theme::mix(fill, theme::ink_600(), hover.max(press)), Stroke::new(1.0, theme::mix(line, hot(), hover)), StrokeKind::Inside);
    };
    match variant {
        Variant::Primary => {
            p.rect_filled(r, radius, theme::mix(theme::accent(), theme::accent_hover(), hover));
            theme::on_accent()
        }
        Variant::Secondary => {
            lined(theme::ink_850(), theme::alpha(theme::accent(), 0.75));
            theme::fg()
        }
        Variant::Glass => {
            lined(theme::ink_900(), dim());
            theme::fg()
        }
        Variant::Ghost => {
            if hover > 0.001 {
                p.rect_stroke(r, radius, Stroke::new(1.0, theme::alpha(theme::accent(), hover)), StrokeKind::Inside);
            }
            theme::mix(theme::fg_2(), hot(), hover)
        }
        Variant::Danger => {
            p.rect_filled(r, radius, theme::alpha(theme::DANGER, 0.15 + 0.07 * hover));
            theme::mix(theme::fg(), hot(), hover)
        }
        Variant::Warn => {
            p.rect_filled(r, radius, theme::alpha(theme::WARN, 0.16 + 0.08 * hover));
            theme::mix(theme::fg(), hot(), hover)
        }
        Variant::Stop => {
            p.rect_filled(r, radius, theme::DANGER);
            theme::ink_950()
        }
    }
}

/// A switch: a block at one end of its slot. On, it is lit and a stroke stands where it was; off, it is an empty outline.
pub fn switch(p: &Painter, slot: Rect, at: f32, lit: f32, hover: bool) {
    let line = theme::mix(theme::fg_4(), theme::accent(), lit.max(if hover { 0.6 } else { 0.0 }));
    cut_box(p, slot, 5.0, theme::ink_900(), Stroke::new(1.0, line));
    // (Some pages have a smaller one, or one that is zoomed.)
    let edge = (slot.height() * 0.16).clamp(2.0, 4.0);
    let side = slot.height() - 2.0 * edge;
    let block = Rect::from_min_size(pos2(slot.left() + edge + at * (slot.width() - 2.0 * edge - side), slot.top() + edge), Vec2::splat(side));
    cut_box(p, block, 3.0, theme::alpha(theme::accent(), lit), Stroke::new(1.0, line));
    if lit > 0.02 {
        let (x, half) = (slot.left() + edge + side * 0.5, slot.height() * 0.2);
        p.line_segment([pos2(x, slot.center().y - half), pos2(x, slot.center().y + half)], Stroke::new(2.0, theme::alpha(theme::accent(), lit)));
    }
}

/// How full something is: a row of blocks, lit up to there (a thin one is a plain bar).
pub fn level(p: &Painter, r: Rect, f: f32, color: Color32) {
    let (block, gap) = (6.0, 2.0);
    let n = ((r.width() + gap) / (block + gap)).floor() as usize;
    let f = f.clamp(0.0, 1.0);
    if r.height() < 6.0 || n < 4 {
        p.rect_filled(r, 0.0, edge());
        p.rect_filled(Rect::from_min_size(r.min, vec2(r.width() * f, r.height())), 0.0, color);
        return;
    }
    // (They fill the width whatever it is.)
    let step = (r.width() + gap) / n as f32;
    let lit = if f <= 0.0 { 0 } else { ((n as f32 * f).round() as usize).clamp(1, n) };
    let ppp = p.ctx().pixels_per_point();
    let mut mesh = Mesh::default();
    for i in 0..n {
        let b = Rect::from_min_size(pos2(r.left() + i as f32 * step, r.top()), vec2(step - gap, r.height()));
        mesh.add_colored_rect(snapped(b, ppp), if i < lit { color } else { edge() });
    }
    p.add(Shape::mesh(mesh));
}

/// The line round a field, and the brackets of the one being written in.
pub(crate) fn field(p: &Painter, r: Rect, radius: f32, focus: f32) {
    p.rect_stroke(r, theme::radius(radius), Stroke::new(1.0, theme::mix(dim(), theme::accent(), focus)), StrokeKind::Inside);
    if focus > 0.01 {
        brackets(p, r.expand(4.0), 9.0, Stroke::new(2.0, theme::alpha(hot(), focus)));
    }
}

/// The step of the ground's dots, and how large they are.
const DOTS: (f32, f32) = (16.0, 2.0);

/// The ground of a window or a page: nearly black, with N4N0's dots. One picture of one dot, laid out by the painter.
pub fn ground(painter: &Painter, rect: Rect) {
    painter.rect_filled(rect, 0.0, theme::ink_950());
    let ctx = painter.ctx();
    let side = (DOTS.0 * ctx.pixels_per_point()).round().max(4.0) as usize;
    let dot = ((DOTS.1 * ctx.pixels_per_point()).round().max(1.0) as usize).min(side);
    let id = egui::Id::unique("orbiters-retro-dots");
    let held: Option<(usize, egui::TextureHandle)> = ctx.data(|d| d.get_temp(id));
    let texture = match held {
        Some((of, t)) if of == side => t,
        _ => {
            let mut image = egui::ColorImage::filled([side, side], Color32::TRANSPARENT);
            for y in 0..dot {
                for x in 0..dot {
                    image.pixels[(side / 2 + y) * side + side / 2 + x] = Color32::WHITE;
                }
            }
            let options = egui::TextureOptions { wrap_mode: egui::TextureWrapMode::Repeat, ..egui::TextureOptions::NEAREST };
            let t = ctx.load_texture("retro dots", image, options); // i18n: not shown (a texture's name)
            ctx.data_mut(|d| d.insert_temp(id, (side, t.clone())));
            t
        }
    };
    let step = side as f32 / ctx.pixels_per_point();
    painter.add(rows_of_dots(rect, step, [side / 2, dot].map(|v| v as f32 / ctx.pixels_per_point()), texture.id(), ramp_now().at(GRID)));
}

/// The picture of a dot laid over `rect` every `step`, only where a row of dots is (`[from, high]` in each step): the clear rows
/// between them are most of a window, and going over them took 0.8 ms of a frame at 2560x1440 on a UHD 770.
fn rows_of_dots(rect: Rect, step: f32, [from, high]: [f32; 2], texture: TextureId, color: Color32) -> Shape {
    let mut mesh = Mesh::with_texture(texture);
    for row in 0..(rect.height() / step).ceil() as usize {
        let top = row as f32 * step + from;
        let [top, bottom] = [top, top + high].map(|y| y.min(rect.height()));
        if bottom > top {
            let area = Rect::from_min_max(rect.min + vec2(0.0, top), pos2(rect.right(), rect.top() + bottom));
            mesh.add_rect_with_uv(area, Rect::from_min_max(pos2(0.0, top / step), pos2(rect.width() / step, bottom / step)), color);
        }
    }
    Shape::mesh(mesh)
}

/// What is to be gone over at the end of a pass, for this theme and for those of [`crate::cells`]: where nothing changes, and the layers.
pub(crate) fn said(ctx: &Context) -> (Vec<(LayerId, Rect)>, Vec<LayerId>) {
    let kept = KEPT.with(|k| std::mem::take(&mut *k.borrow_mut()));
    let mut layers: Vec<LayerId> = ctx.memory(|m| m.layer_ids().collect());
    // (Each once: what is gone over twice is changed twice.)
    for layer in TOLD.with(|t| std::mem::take(&mut *t.borrow_mut())).into_iter().chain([LayerId::background()]) {
        if !layers.contains(&layer) {
            layers.push(layer);
        }
    }
    (kept, layers)
}

/// The end of a pass in the retro theme: what its layers hold is drawn as the theme has it, and the painter told of its pictures.
pub(crate) fn finish(ctx: &Context) {
    let looks::Theme::Retro { color, pictures } = looks::now().theme else {
        egui_wgpu::mono::set(None);
        return;
    };
    let (kept, layers) = said(ctx);
    let ppp = ctx.pixels_per_point();
    let masks = seen_by(color, |all| {
        let mut pass = Pass { ppp, under: Vec::new(), kept: Vec::new(), said: Vec::new(), clip: Rect::EVERYTHING, masks: HashSet::new(), ink: all.ramp.at(GROUND), all };
        ctx.graphics_mut(|g| {
            for layer in layers {
                let Some(list) = g.get_mut(layer) else { continue };
                pass.under.clear();
                pass.kept.clear();
                pass.kept.extend(kept.iter().filter(|(l, _)| *l == layer).map(|(_, r)| *r));
                for i in 0..list.next_idx().0 {
                    list.mutate_shape(egui::layers::ShapeIdx(i), |s| {
                        pass.clip = s.clip_rect;
                        pass.shape(&mut s.shape);
                    });
                }
            }
        });
        pass.masks
    });
    egui_wgpu::mono::set((!pictures).then(|| {
        let c = seen_by(color, |all| all.ramp.at(LINE));
        egui_wgpu::mono::Mono { color: [c.r(), c.g(), c.b()], keep: masks }
    }));
}

/// Something words may lie on: the step and the opacity at its corners (top left, top right, bottom left, bottom right), as a
/// veil that fades out is dark at one end only.
struct Under {
    area: Rect,
    corners: [(f32, f32); 4],
    bright: bool,
}

/// Pages write light words on a picture, over a veil of their own: it counts as something dark.
const PICTURE: f32 = 0.3;
/// How light (OKLCH) what lies under a word may be before a dark word is read better on it than a light one.
const TURN: f32 = 0.54;

struct Pass<'a> {
    all: &'a mut All,
    ppp: f32,
    /// What is bright and large enough to carry words, in the order drawn; what lies on such a thing is noted too.
    under: Vec<Under>,
    kept: Vec<Rect>,
    /// Small boxes that say themselves that something is wrong or a warning.
    said: Vec<Rect>,
    /// What the shape in hand is cut to.
    clip: Rect,
    /// Pictures that are a shape in a colour (a logo, a drawn icon), whose colour is ours already; and those that keep theirs.
    masks: HashSet<TextureId>,
    ink: Color32,
}

impl Pass<'_> {
    fn to(&mut self, c: Color32) -> Color32 {
        self.all.see(c).to
    }

    fn at(&self, step: f32, opacity: f32) -> Color32 {
        self.all.ramp.at(step).gamma_multiply(opacity.clamp(0.0, 1.0))
    }

    /// The colour `c` of a mark or a word at `p`: dark where something bright lies under it.
    fn on(&mut self, c: Color32, p: Pos2) -> Color32 {
        let seen = self.all.see(c);
        if seen.step > 0.42 && self.light_under(p) > TURN {
            // (What is quiet there stays quieter than what is not.)
            return self.ink.gamma_multiply(f32::from(c.a()) / 255.0);
        }
        seen.to
    }

    /// How light it is at `p`, by all that lies there: a veil over a bright plate makes it dark again.
    fn light_under(&self, p: Pos2) -> f32 {
        let (mut light, mut through) = (0.0, 1.0);
        for u in self.under.iter().rev().filter(|u| u.area.contains(p)) {
            let at = ((p - u.area.min) / u.area.size().max(Vec2::splat(1.0))).clamp(Vec2::ZERO, Vec2::splat(1.0));
            let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
            let of = |f: fn(&(f32, f32)) -> f32| {
                let [a, b, c, d] = u.corners.each_ref().map(f);
                mix(mix(a, b, at.x), mix(c, d, at.x), at.y)
            };
            let opacity = of(|c| c.1);
            light += through * opacity * self.all.ramp.light(of(|c| c.0));
            through *= 1.0 - opacity;
            if through < 0.02 {
                break;
            }
        }
        light + through * PANEL
    }

    /// A line's colour: a hairline of a little white is a line of this theme.
    fn line(&mut self, c: Color32, p: Pos2) -> Color32 {
        let seen = self.all.see(c);
        if c.a() > 0 && c.a() < 48 && seen.sign == Sign::None && seen.step > QUIET {
            return self.at(EDGE, f32::from(c.a()) / 255.0 * 18.0);
        }
        self.on(c, p)
    }

    fn shape(&mut self, s: &mut Shape) {
        if !self.kept.is_empty() {
            let area = s.visual_bounding_rect().intersect(self.clip);
            if self.kept.iter().any(|k| k.contains_rect(area)) {
                self.keep_pictures(s);
                return;
            }
        }
        match s {
            Shape::Vec(all) => all.iter_mut().for_each(|s| self.shape(s)),
            Shape::Text(t) => {
                if let Some(more) = self.text(t) {
                    let text = std::mem::replace(s, Shape::Noop);
                    *s = Shape::Vec(vec![more, text]);
                }
            }
            Shape::Rect(r) => {
                if let Some(new) = self.rect(r) {
                    *s = new;
                }
            }
            Shape::Circle(c) => *s = self.circle(c),
            Shape::Mesh(m) => self.mesh(m),
            Shape::Path(p) => {
                let at = p.points.iter().fold(Vec2::ZERO, |a, v| a + v.to_vec2()) / p.points.len().max(1) as f32;
                if p.fill != Color32::TRANSPARENT {
                    p.fill = self.on(p.fill, at.to_pos2());
                    self.lies(Rect::from_points(&p.points), p.fill);
                }
                self.path_stroke(&mut p.stroke, at.to_pos2());
            }
            Shape::LineSegment { points, stroke } => stroke.color = self.line(stroke.color, points[0].lerp(points[1], 0.5)),
            Shape::Ellipse(e) => {
                e.fill = self.on(e.fill, e.center);
                e.stroke.color = self.line(e.stroke.color, e.center);
            }
            Shape::QuadraticBezier(b) => {
                b.fill = self.on(b.fill, b.points[1]);
                self.path_stroke(&mut b.stroke, b.points[1]);
            }
            Shape::CubicBezier(b) => {
                b.fill = self.on(b.fill, b.points[1]);
                self.path_stroke(&mut b.stroke, b.points[1]);
            }
            Shape::Band(b) => {
                b.fill = self.to(b.fill);
                b.stroke.color = self.to(b.stroke.color);
            }
            Shape::Noop | Shape::Callback(_) => {}
        }
    }

    /// The painter leaves the pictures of a shape that keeps its colours as they are.
    fn keep_pictures(&mut self, s: &Shape) {
        match s {
            Shape::Vec(all) => all.iter().for_each(|s| self.keep_pictures(s)),
            Shape::Mesh(m) => drop(self.masks.insert(m.texture_id)),
            Shape::Rect(r) => drop(r.brush.as_ref().map(|b| self.masks.insert(b.fill_texture_id))),
            _ => {}
        }
    }

    fn path_stroke(&mut self, stroke: &mut egui::epaint::PathStroke, p: Pos2) {
        if let ColorMode::Solid(c) = &mut stroke.color {
            *c = self.line(*c, p);
        }
    }

    /// Notes that a thing of the colour `c`, as drawn, lies at `area`.
    fn lies(&mut self, area: Rect, c: Color32) {
        if c.a() > 0 {
            let step = self.all.see(c).step;
            self.note(area, [(step, f32::from(c.a()) / 255.0); 4]);
        }
    }

    fn note(&mut self, area: Rect, corners: [(f32, f32); 4]) {
        // (What is not bright matters only on what is.)
        let bright = corners.iter().any(|(step, opacity)| *step > 0.6 && *opacity > 0.45);
        // (No word fits on the filled part of a slider, and its handle is no mark on it.)
        if bright && area.width().min(area.height()) < 12.0 {
            return;
        }
        if self.under.len() < 512 && area.intersects(self.clip) && (bright || self.under.iter().any(|u| u.bright && u.area.intersects(area))) {
            self.under.push(Under { area, corners, bright });
        }
    }

    fn mesh(&mut self, m: &mut Arc<Mesh>) {
        if m.texture_id != TextureId::default() {
            // A tint that is not a plain white makes a shape of a picture: a logo, an icon of ours.
            let Some(tint) = m.vertices.iter().map(|v| v.color).find(|c| c.a() > 0) else { return };
            let least = tint.r().min(tint.g()).min(tint.b());
            if i32::from(tint.a()) - i32::from(least) <= 2 {
                if !self.under.is_empty() {
                    self.note(m.calc_bounds(), [(PICTURE, f32::from(tint.a()) / 255.0); 4]);
                }
                return;
            }
            self.masks.insert(m.texture_id);
            let at = m.calc_bounds().center();
            for v in &mut Arc::make_mut(m).vertices {
                v.color = self.on(v.color, at);
            }
            return;
        }
        if m.vertices.iter().any(|v| self.all.see(v.color).to != v.color) {
            for v in &mut Arc::make_mut(m).vertices {
                v.color = self.all.see(v.color).to;
            }
        }
        if m.texture_id == TextureId::default() && m.vertices.len() <= 128 {
            // What it is at each corner: its vertex nearest to that, or the one just inside it where that is the soft edge, which
            // has no colour.
            let area = m.calc_bounds();
            let corners = [area.left_top(), area.right_top(), area.left_bottom(), area.right_bottom()].map(|corner| {
                let nearest = |seen: bool| m.vertices.iter().filter(|v| !seen || v.color.a() > 0).map(|v| (v.pos.distance(corner), v.color)).min_by(|a, b| a.0.total_cmp(&b.0));
                match (nearest(false), nearest(true)) {
                    (Some((edge, _)), Some((d, c))) if d < edge + 2.5 => (self.all.see(c).step, f32::from(c.a()) / 255.0),
                    _ => (0.0, 0.0),
                }
            });
            self.note(area, corners);
        }
    }

    /// The colours of a text; what goes under it when they said something.
    fn text(&mut self, t: &mut TextShape) -> Option<Shape> {
        let at = t.galley.rect.translate(t.pos.to_vec2()).center();
        let sections = &t.galley.job.sections;
        let own = |c: Color32| c != Color32::PLACEHOLDER;
        let first = t.override_text_color.unwrap_or_else(|| sections.first().map(|s| s.format.color).filter(|c| own(*c)).unwrap_or(t.fallback_color));
        let seen = self.all.see(first);
        let same = t.override_text_color.is_some() || sections.iter().all(|s| s.format.color == sections[0].format.color);
        if same {
            let word = if matches!(seen.sign, Sign::Danger | Sign::Warn | Sign::Rec) { self.at(TEXT, f32::from(first.a()) / 255.0) } else { first };
            let to = self.on(word, at);
            if to != first {
                t.override_text_color = Some(to);
            }
        } else if sections.iter().any(|s| own(s.format.color) && self.all.see(s.format.color).to != s.format.color) || self.on(first, at) != seen.to {
            let galley = Arc::make_mut(&mut t.galley);
            for row in &mut galley.rows {
                for v in &mut Arc::make_mut(&mut row.row).visuals.mesh.vertices {
                    if own(v.color) {
                        v.color = self.on(v.color, at);
                    }
                }
            }
            t.fallback_color = self.on(t.fallback_color, at);
        } else {
            t.fallback_color = self.on(t.fallback_color, at);
        }
        if let Some(under) = Some(t.underline).filter(|u| u.width > 0.0) {
            t.underline.color = self.on(under.color, at);
        }
        // (The line of a small box round them says it, and there is no room for another between it and them.)
        if !same || t.angle != 0.0 || !matches!(seen.sign, Sign::Danger | Sign::Warn) || first.a() < 40 || t.galley.job.text.chars().count() < 3 || self.said.iter().any(|b| b.contains(at)) {
            return None;
        }
        self.under(t, seen.sign, f32::from(first.a()) / 255.0, at)
    }

    /// What says that words are a warning or something wrong: dots, or teeth, under them; at their side when they are many.
    fn under(&mut self, t: &TextShape, sign: Sign, opacity: f32, at: Pos2) -> Option<Shape> {
        let on = self.at(LINE, opacity);
        let stroke = Stroke::new(whole(1.0, self.ppp), self.on(on, at));
        if t.galley.rows.len() > 1 {
            let area = t.galley.rect.translate(t.pos.to_vec2());
            let strip = Rect::from_min_max(pos2(area.left() - 9.0, area.top() + 2.0), pos2(area.left() - 5.0, area.bottom() - 2.0));
            return Some(match sign {
                Sign::Danger => tape(strip, 3.0, 6.0, stroke.color),
                _ => Shape::Vec(Shape::dashed_line(&[strip.center_top(), strip.center_bottom()], Stroke::new(whole(2.0, self.ppp), stroke.color), 3.0, 3.0)),
            });
        }
        let row = t.galley.rows.first()?;
        let r = row.rect().translate(t.pos.to_vec2());
        let size = t.galley.job.sections.first().map_or(12.0, |s| s.format.font_id.size);
        let y = (r.center().y + size * 0.62).min(r.bottom() + 1.0);
        if sign == Sign::Warn {
            let line = [pos2(r.left(), y + 1.0), pos2(r.right(), y + 1.0)];
            return Some(Shape::Vec(Shape::dashed_line(&line, Stroke::new(whole(1.5, self.ppp), stroke.color), 2.0, 3.0)));
        }
        let n = (r.width() / 3.0).floor().max(1.0) as usize;
        let points = (0..=n).map(|i| pos2(r.left() + i as f32 * 3.0, y + if i % 2 == 0 { 2.0 } else { 0.0 })).collect();
        Some(Shape::line(points, stroke))
    }

    fn circle(&mut self, c: &CircleShape) -> Shape {
        let seen = self.all.see(c.fill);
        let r = c.radius;
        if r <= 7.5 && c.fill.a() > 0 {
            let color = self.on(c.fill, c.center);
            // The ring a dot is cut out of what it lies on with.
            if seen.dot == Sign::None && seen.step < 0.42 {
                self.lies(Rect::from_center_size(c.center, Vec2::splat(r * 2.2)), color);
                return Shape::rect_filled(Rect::from_center_size(c.center, Vec2::splat(r * 2.2)), 0.0, color);
            }
            // (Off is drawn in the faintest words' colour.)
            let said = if seen.dot == Sign::None && seen.step > 0.6 { Sign::Ok } else { seen.dot };
            return sign(c.center, r, said, color);
        }
        // The glow round a dot.
        if r <= 13.0 && c.stroke.width == 0.0 && seen.dot != Sign::None && c.fill.a() < 64 {
            return Shape::Noop;
        }
        let area = Rect::from_center_size(c.center, Vec2::splat(r * 2.0));
        let fill = if c.fill.a() > 0 { self.on(c.fill, c.center) } else { c.fill };
        let ring = Stroke::new(c.stroke.width, if c.stroke.width > 0.0 { self.line(c.stroke.color, c.center) } else { Color32::TRANSPARENT });
        self.lies(area, fill);
        // (A button over a picture.)
        let ring = if ring.width == 0.0 && seen.step < 0.42 && (0.35..0.95).contains(&(f32::from(c.fill.a()) / 255.0)) && r < 40.0 { Stroke::new(1.0, self.at(DIM, 1.0)) } else { ring };
        box_shape(area.expand(c.stroke.width * 0.5), [round_cut(r); 4], fill, ring, self.ppp)
    }

    fn rect(&mut self, r: &mut RectShape) -> Option<Shape> {
        if r.blur_width > 0.0 {
            return Some(Shape::Noop);
        }
        let side = r.rect.width().min(r.rect.height());
        let c = r.corner_radius;
        let radii = [c.nw, c.ne, c.se, c.sw].map(f32::from);
        let round = radii.into_iter().fold(0.0, f32::max) >= 1.0;
        if let Some(brush) = &r.brush {
            // A picture, or a tinted shape of one.
            let plain = r.fill == Color32::WHITE || i32::from(r.fill.a()) - i32::from(r.fill.r().min(r.fill.g()).min(r.fill.b())) <= 2;
            if !plain && brush.fill_texture_id != TextureId::default() {
                self.masks.insert(brush.fill_texture_id);
                r.fill = self.on(r.fill, r.rect.center());
            } else if plain && !self.under.is_empty() {
                self.note(r.rect, [(PICTURE, f32::from(r.fill.a()) / 255.0); 4]);
            }
            r.stroke.color = self.line(r.stroke.color, r.rect.center());
            if !round {
                return None;
            }
            let rect = snapped(r.rect, self.ppp);
            let points = cut_points(rect, radii.map(|v| cut(v, side)));
            let mut parts = vec![Shape::mesh(paint::texture_mesh(&points, rect, brush.fill_texture_id, brush.uv, r.fill, 0.5 / self.ppp))];
            if r.stroke.width > 0.0 {
                parts.push(box_shape(rect, radii.map(|v| cut(v, side)), Color32::TRANSPARENT, r.stroke, self.ppp));
            }
            return Some(Shape::Vec(parts));
        }
        let seen = self.all.see(r.fill);
        let opacity = f32::from(r.fill.a()) / 255.0;
        let solid = opacity > 0.45;
        // A dot drawn as a rectangle.
        if round && side <= 12.0 && (r.rect.width() - r.rect.height()).abs() < 1.0 && c.nw as f32 >= side * 0.4 {
            return Some(self.circle(&CircleShape { center: r.rect.center(), radius: side * 0.5, fill: r.fill, stroke: r.stroke }));
        }
        let at = r.rect.center();
        let said = seen.sign;
        let warns = matches!(said, Sign::Warn | Sign::Danger | Sign::Rec);
        let mut fill = if r.fill.a() == 0 { r.fill } else { self.on(r.fill, at) };
        let stroked = r.stroke.width > 0.0 && r.stroke.color.a() > 0;
        let edge = if stroked { self.all.see(r.stroke.color).sign } else { Sign::None };
        let mut stroke = Stroke::new(r.stroke.width, if stroked { self.line(r.stroke.color, at) } else { Color32::TRANSPARENT });
        let boxed = round && side >= 14.0;
        // A veil under a few words over a picture: pictures are of the words' colour here, so it lets less of them through.
        if boxed && side <= 44.0 && seen.step < 0.25 && opacity > 0.3 && opacity < 0.9 {
            fill = self.at(seen.step, (opacity + (opacity - 0.3) * 2.9).min(0.9));
        }
        self.lies(r.rect, fill);
        if boxed && side <= 32.0 && ((warns && !solid) || matches!(edge, Sign::Warn | Sign::Danger)) {
            self.said.push(r.rect);
        }
        if warns && !solid && boxed {
            fill = self.at(PANEL, opacity * 7.0);
        }
        // What lies there as a thing of its own has a line round it, whatever it was told apart by.
        if !stroked && boxed && r.fill.a() > 0 {
            let lined = match said {
                Sign::Warn | Sign::Danger | Sign::Rec if !solid => Some(self.at(LINE, opacity * 7.0)),
                _ if solid && seen.step < 0.42 => Some(self.at(EDGE, opacity)),
                _ if !solid && seen.step > QUIET && seen.step < 0.84 && opacity > 0.07 => Some(self.at(0.6, opacity * 8.0)),
                _ if !solid && seen.step > QUIET && opacity > if side <= 26.0 { 0.045 } else { 0.025 } => Some(self.at(EDGE, opacity * 16.0)),
                _ => None,
            };
            if let Some(color) = lined {
                stroke = Stroke::new(1.0, color);
            }
        }
        if !round {
            r.fill = fill;
            r.stroke = Stroke::new(r.stroke.width, stroke.color);
            return None;
        }
        // (A track and its fill are bars.)
        let cuts = radii.map(|v| if side < 14.0 { 0.0 } else { cut(v, side) });
        let out = match r.stroke_kind {
            _ if !stroked => 0.0,
            StrokeKind::Inside => 0.0,
            StrokeKind::Middle => 0.5,
            StrokeKind::Outside => 1.0,
        } * r.stroke.width;
        let rect = r.rect.expand(out);
        let dashed = (warns && !solid && said == Sign::Warn && boxed) || edge == Sign::Warn;
        let mut parts = vec![box_shape(rect, cuts, fill, if dashed { Stroke::NONE } else { stroke }, self.ppp)];
        if dashed {
            let mut points = cut_points(snapped(rect, self.ppp).shrink(0.5 / self.ppp), cuts);
            points.push(points[0]);
            parts.push(Shape::Vec(Shape::dashed_line(&points, Stroke::new(whole(1.0, self.ppp), stroke.color), 5.0, 3.0)));
        }
        // (What is live is no danger: its disc says it.)
        if said == Sign::Danger && side >= 6.0 {
            let inner = snapped(r.rect, self.ppp).shrink(if solid { 0.0 } else { 3.0 });
            let wide = inner.width() > 60.0;
            let color = if solid { self.ink } else { self.at(if wide { DIM } else { 0.32 }, opacity * 7.0) };
            let end = |x: f32| Rect::from_min_size(pos2(x, inner.top()), vec2(6.0, inner.height()));
            if !boxed || (!wide && !solid) {
                parts.push(tape(inner, 3.0, 8.0, color));
            } else if wide {
                parts.push(tape(end(inner.left()), 3.0, 7.0, color));
                if solid {
                    parts.push(tape(end(inner.right() - 6.0), 3.0, 7.0, color));
                }
            }
        }
        Some(if parts.len() == 1 { parts.remove(0) } else { Shape::Vec(parts) })
    }
}

/// How much is cut off the corners of what was round, of radius `r`.
pub(crate) fn round_cut(r: f32) -> f32 {
    (r * 0.3).clamp(2.0, 14.0).round()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::contrast;
    use crate::looks::{Looks, Theme};

    /// What goes round a ring is on the square the ring is here, where it would be on the circle: a quarter turn is a quarter of the way.
    #[test]
    fn what_goes_round_a_ring_follows_its_square() {
        let p = Painter::new(Context::default(), LayerId::background(), Rect::EVERYTHING);
        let c = pos2(200.0, 200.0);
        let quarter = std::f32::consts::FRAC_PI_2;
        for (turns, to) in [(0.0, vec2(1.0, 0.0)), (1.0, vec2(0.0, 1.0)), (2.0, vec2(-1.0, 0.0)), (-1.0, vec2(0.0, -1.0)), (5.0, vec2(0.0, 1.0))] {
            let at = on_ring(&p, c, 100.0, turns * quarter);
            assert!(at.distance(c + to * 100.0) < 1.5, "{turns} quarters: {at:?}");
        }
    }

    /// N4N0's, the menus' other colours, and what somebody may pick to see what happens.
    const COLORS: [u32; 16] = [0x2be36a, 0xffb000, 0x35c8ff, 0xff5a4f, 0xb78aff, 0xffffff, 0x000000, 0x0000ff, 0xff0000, 0xffff00, 0x123456, 0x7f7f7f, 0xff6b7a, 0xf5b74f, 0xff4d6d, 0x00da6d];

    fn color(v: u32) -> Color32 {
        Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }

    fn drawn(looks: Looks, page: impl Fn(&Painter)) -> Vec<Shape> {
        let ctx = Context::default();
        crate::install(&ctx);
        let mut out = looks::with(looks, || ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), ..Default::default() }, |ui| page(ui.painter())));
        out.textures_delta.clear();
        out.shapes.into_iter().map(|s| s.shape).collect()
    }

    fn retro(v: u32) -> Looks {
        Looks { theme: Theme::Retro { color: color(v), pictures: false }, ..Looks::ORBITERS }
    }

    #[test]
    fn words_can_be_read_in_every_colour() {
        for c in COLORS {
            let t = tokens(color(c));
            for ground in [t.ink_950, t.ink_900, t.ink_850, t.ink_800, t.ink_750] {
                for (name, word) in [("fg", t.fg), ("fg_2", t.fg_2), ("fg_3", t.fg_3), ("accent", t.accent)] {
                    assert!(contrast(word, ground) >= AA - 0.03, "#{c:06x}: {name} {word:?} on {ground:?} {}", contrast(word, ground));
                }
            }
            assert!(contrast(t.on_accent, t.accent) >= AA && contrast(t.on_accent, t.accent_hover) >= AA, "#{c:06x}");
            // Its own colours are not gone over again, and never taken for a danger.
            let mut all = All::of(color(c));
            for own in [t.ink_950, t.ink_850, t.ink_750, t.ink_600, t.fg, t.fg_2, t.fg_3, t.fg_4, t.accent, t.accent_hover, t.caret] {
                for a in [1.0, 0.5, 0.15] {
                    let own = own.gamma_multiply(a);
                    let seen = all.see(own);
                    assert!(apart(seen.to, own) <= 4 && matches!(seen.sign, Sign::None), "#{c:06x}: {own:?} at {a} became {seen:?}");
                }
            }
            for (meant, sign) in [(theme::DANGER, Sign::Danger), (theme::WARN, Sign::Warn), (theme::REC, Sign::Rec)] {
                for a in [1.0, 0.5, 0.15] {
                    assert_eq!(all.see(meant.gamma_multiply(a)).sign, sign, "#{c:06x} at {a}");
                }
            }
        }
    }

    /// A page of the usual look, with everything it draws by itself, comes out in one hue and without a shadow.
    #[test]
    fn whatever_a_page_draws_comes_out_in_the_one_colour() {
        let shapes = drawn(retro(COLORS[0]), |p| {
            let at = |i: f32| Rect::from_min_size(pos2(10.0, 10.0 + 28.0 * i), vec2(120.0, 24.0));
            p.rect_filled(at(0.0), 8.0, theme::BLUE);
            p.rect_filled(at(1.0), 8.0, theme::alpha(theme::DANGER, 0.15));
            p.rect_filled(at(2.0), 8.0, theme::alpha(theme::WARN, 0.15));
            p.circle_filled(pos2(200.0, 20.0), 5.0, theme::VIOLET);
            paint::shadow(p, at(3.0), 10.0, vec2(0.0, 4.0), 12.0, 0.0, theme::black(0.5));
            crate::widgets::text(p, pos2(200.0, 60.0), egui::Align2::LEFT_CENTER, &theme::Txt::new("Not sent", 13.0).color(theme::DANGER));
            crate::widgets::panel(p, at(4.0), 12.0);
        });
        let hue = Oklch::of(color(COLORS[0])).h;
        let mut colors = Vec::new();
        fn gather(s: &Shape, out: &mut Vec<Color32>) {
            match s {
                Shape::Vec(v) => v.iter().for_each(|s| gather(s, out)),
                Shape::Mesh(m) => out.extend(m.vertices.iter().map(|v| v.color)),
                Shape::Path(p) => {
                    out.push(p.fill);
                    if let ColorMode::Solid(c) = p.stroke.color {
                        out.push(c);
                    }
                }
                Shape::Rect(r) => {
                    assert_eq!(r.blur_width, 0.0);
                    out.extend([r.fill, r.stroke.color]);
                }
                Shape::LineSegment { stroke, .. } => out.push(stroke.color),
                Shape::Text(t) => out.push(t.override_text_color.unwrap_or(t.fallback_color)),
                _ => {}
            }
        }
        shapes.iter().for_each(|s| gather(s, &mut colors));
        let solid: Vec<_> = colors.into_iter().filter(|c| c.a() == 255 && Oklch::of(*c).c > 0.03).collect();
        assert!(solid.len() > 5);
        for c in solid {
            let h = Oklch::of(c).h;
            assert!((h - hue).abs() < 6.0, "{c:?} is of hue {h}, not {hue}");
        }
    }

    /// A photo being edited, larger than what it is cut to: not in the one colour, as the picture beside it is.
    #[test]
    fn a_picture_being_made_keeps_its_colours_and_the_next_one_does_not() {
        let (made, shown) = (TextureId::User(1), TextureId::User(2));
        let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        let canvas = Rect::from_min_size(pos2(20.0, 20.0), Vec2::splat(60.0));
        drawn(retro(COLORS[0]), |p| {
            keep(p, canvas);
            p.with_clip_rect(canvas).image(made, canvas.expand(30.0), whole, Color32::WHITE);
            p.image(shown, canvas.translate(vec2(100.0, 0.0)), whole, Color32::WHITE);
        });
        let kept = egui_wgpu::mono::now().expect("pictures are in the one colour").keep;
        assert!(kept.contains(&made) && !kept.contains(&shown), "{kept:?}");
    }

    /// What floats on a layer of its own is not left out: egui does not name a layer that no area holds.
    #[test]
    fn a_tooltip_on_a_layer_of_its_own_is_gone_over_too() {
        let blue = |shapes: &[Shape]| shapes.iter().any(|s| matches!(s, Shape::Rect(r) if r.fill == theme::BLUE));
        let page = |p: &Painter| {
            let over = crate::front::painter(p.ctx(), LayerId::new(egui::Order::Tooltip, egui::Id::unique("tip")));
            over.rect_filled(Rect::from_min_size(pos2(10.0, 10.0), vec2(40.0, 40.0)), 0.0, theme::BLUE);
        };
        assert!(blue(&drawn(Looks::ORBITERS, page)));
        assert!(!blue(&drawn(retro(COLORS[0]), page)));
    }

    /// Going back to the usual theme leaves nothing: what a page draws is what it drew before.
    #[test]
    fn the_usual_look_is_as_it_was_after_the_retro_one() {
        let page = |p: &Painter| {
            crate::widgets::panel(p, Rect::from_min_size(pos2(10.0, 10.0), vec2(200.0, 100.0)), 16.0);
            p.rect_filled(Rect::from_min_size(pos2(20.0, 20.0), vec2(80.0, 32.0)), 16.0, theme::alpha(theme::DANGER, 0.15));
            p.circle_filled(pos2(150.0, 30.0), 5.0, theme::WARN);
            crate::widgets::text(p, pos2(20.0, 80.0), egui::Align2::LEFT_CENTER, &theme::Txt::new("Not sent", 13.0).color(theme::DANGER));
        };
        let before = format!("{:?}", drawn(Looks::ORBITERS, page));
        assert_ne!(before, format!("{:?}", drawn(retro(COLORS[0]), page)));
        assert_eq!(before, format!("{:?}", drawn(Looks::ORBITERS, page)));
    }

    /// On a bright plate under a veil that is dark at the left: the name there is read on the veil, what is written at the right on
    /// the plate.
    #[test]
    fn words_are_judged_by_all_that_lies_under_them() {
        let shapes = drawn(retro(COLORS[0]), |p| {
            let r = Rect::from_min_size(pos2(10.0, 10.0), vec2(300.0, 40.0));
            let plate = paint::squircle_points(r, 12.0);
            paint::fill_convex(p, &plate, |_| theme::WARN);
            paint::fill_convex(p, &plate, |at| theme::black(0.8 * (1.0 - (at.x - r.left()) / r.width()).clamp(0.0, 1.0)));
            for x in [60.0, 280.0] {
                crate::widgets::text(p, pos2(x, r.center().y), egui::Align2::CENTER_CENTER, &theme::Txt::new("Nova", 13.0).color(theme::fg()));
            }
        });
        let words: Vec<f32> = shapes.iter().filter_map(|s| if let Shape::Text(t) = s { Some(t.override_text_color.unwrap_or(t.fallback_color)) } else { None }).map(crate::look::luminance).collect();
        assert!(words.len() == 2 && words[0] > 0.5 && words[1] < 0.02, "{words:?}");
    }

    #[test]
    fn a_handle_a_tinted_picture_and_a_warning_are_drawn_for_what_lies_under_them() {
        let light = |c: Color32| crate::look::luminance(c);
        let shapes = drawn(retro(COLORS[0]), |p| {
            // A slider full to its handle.
            p.rect_filled(Rect::from_min_size(pos2(0.0, 7.0), vec2(200.0, 6.0)), 3.0, theme::accent());
            p.circle_filled(pos2(190.0, 10.0), 9.0, Color32::WHITE);
            // Words made into a picture, on a lit row.
            let row = Rect::from_min_size(pos2(0.0, 40.0), vec2(200.0, 40.0));
            p.rect_filled(row, 10.0, theme::accent());
            p.image(TextureId::User(7), row.shrink(8.0), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), theme::fg());
            // Two small words in a box that says it is a warning.
            let chip = Rect::from_min_size(pos2(0.0, 100.0), vec2(80.0, 18.0));
            p.rect_filled(chip, 9.0, theme::alpha(theme::WARN, 0.14));
            crate::widgets::text(p, chip.center(), egui::Align2::CENTER_CENTER, &theme::Txt::new("dev mode", 10.5).color(theme::WARN));
        });
        fn handle(s: &Shape) -> Option<Color32> {
            match s {
                Shape::Vec(all) => all.iter().find_map(handle),
                Shape::Path(p) => Some(p.fill),
                Shape::Rect(r) => Some(r.fill),
                Shape::Mesh(m) => m.vertices.first().map(|v| v.color),
                _ => None,
            }
        }
        assert!(light(handle(&shapes[1]).expect("a handle")) > 0.5, "{:?}", shapes[1]);
        assert!(light(handle(&shapes[3]).expect("a picture")) < 0.02, "{:?}", shapes[3]);
        assert!(matches!(shapes.last(), Some(Shape::Text(_))), "no line of its own under it: {:?}", shapes.last());
    }

    #[test]
    fn words_on_something_bright_are_dark() {
        let shapes = drawn(retro(COLORS[0]), |p| {
            let r = Rect::from_min_size(pos2(10.0, 10.0), vec2(160.0, 40.0));
            p.rect_filled(r, 20.0, theme::DANGER);
            crate::widgets::text(p, r.center(), egui::Align2::CENTER_CENTER, &theme::Txt::new("Stop", 13.0).color(Color32::WHITE));
        });
        let Some(Shape::Text(t)) = shapes.last() else { panic!("{shapes:?}") };
        assert!(contrast(t.override_text_color.expect("changed"), theme::DANGER) > AA);
        assert!(crate::look::luminance(t.override_text_color.unwrap()) < 0.02);
    }
}
