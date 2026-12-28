//! The mark's animations (batch 1261, chosen by the owner among 42 drawn for him): each is an opening, played once as the mark
//! appears, and a hover that is its relative and answers where the pointer is. They are ported as he saw them, from the canvas they
//! were drawn on: times, colours and easing are its own, and the numbers below are in the mark's units (940 by 822).
//!
//! Each is a function of the time alone: the same moment is the same picture. An opening ends, and a hover begins and ends, on the
//! mark at rest.

use super::sheet::{Sheet, P};
use super::SHAPES;
use egui::Color32;
use orbiters_i18n::{mark, tr};
use std::f32::consts::PI;
use std::sync::OnceLock;

/// An opening and its hover.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Duo {
    /// A station's split-flap board.
    Departures,
    /// Four buildings, seen from above in the end.
    CityBlock,
    /// A broad pen.
    InOneGo,
    /// Four keys.
    #[default]
    Typed,
}

impl Duo {
    /// As they are offered.
    pub const ALL: [Duo; 4] = [Duo::Typed, Duo::Departures, Duo::CityBlock, Duo::InOneGo];

    /// As the settings have it.
    pub const fn id(self) -> &'static str {
        match self {
            Duo::Departures => "departures",
            Duo::CityBlock => "city_block",
            Duo::InOneGo => "in_one_go",
            Duo::Typed => "typed",
        }
    }

    /// The one of `id`; what this version does not know is [`Duo::Typed`].
    pub fn from_id(id: &str) -> Self {
        Self::ALL.into_iter().find(|d| d.id() == id).unwrap_or_default()
    }

    pub fn name(self) -> &'static str {
        tr(match self {
            Duo::Departures => mark("Departures"),
            Duo::CityBlock => mark("City block"),
            Duo::InOneGo => mark("In one go"),
            Duo::Typed => mark("Typed"),
        })
    }

    /// How long its opening lasts (seconds).
    pub const fn len(self) -> f32 {
        match self {
            Duo::Departures => 1.4,
            Duo::CityBlock => 1.6,
            Duo::InOneGo => 1.45,
            Duo::Typed => 1.35,
        }
    }

    /// How long its hover takes to come up, and to leave.
    pub const fn comes_and_goes(self) -> (f32, f32) {
        match self {
            Duo::Departures => (0.08, 0.3),
            Duo::CityBlock | Duo::InOneGo => (0.15, 0.4),
            Duo::Typed => (0.15, 0.35),
        }
    }

    /// How far it goes past the mark at its left, over it, at its right and under it, in its widths.
    pub(super) const fn reach(self) -> [f32; 4] {
        match self {
            Duo::Departures | Duo::InOneGo => [0.0; 4],
            Duo::CityBlock => [0.2, 0.52, 0.2, 0.2],
            Duo::Typed => [0.24, 0.3, 0.24, 0.24],
        }
    }

    /// While the pointer stays where it is: how long its picture stays the same from `t` on (seconds). 0: it moves now.
    pub(super) fn still_for(self, t: f32) -> f32 {
        match self {
            Duo::CityBlock if t >= 0.8 => f32::INFINITY,
            Duo::Typed if t >= 0.5 + 3.0 * 0.04 => f32::INFINITY,
            Duo::Departures if t % TURN > LATE[3] + 0.6 => TURN - t % TURN,
            _ => 0.0,
        }
    }

    pub(super) fn opening(self, s: &mut Sheet, inks: &Inks, t: f32) {
        match self {
            Duo::Departures => departures_opening(s, inks, t),
            Duo::CityBlock => city_opening(s, inks, t),
            Duo::InOneGo => pen_opening(s, inks, t),
            Duo::Typed => typed_opening(s, inks, t),
        }
    }

    /// `t` seconds after the pointer came, `k` of the way up, the pointer at `m`.
    pub(super) fn hover(self, s: &mut Sheet, inks: &Inks, t: f32, k: f32, m: P) {
        match self {
            Duo::Departures => departures_hover(s, inks, t, k),
            Duo::CityBlock => city_hover(s, inks, t, k, m),
            Duo::InOneGo => pen_hover(s, inks, t, k),
            Duo::Typed => typed_hover(s, inks, t, k, m),
        }
    }
}

/// What they are drawn in: the mark's own colour now, and the brand's greens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Inks {
    pub mark: Color32,
    accent: Color32,
    lime: Color32,
    mint: Color32,
    /// What a card shines in as it falls.
    flash: Color32,
    /// Light is drawn round what is lit (the looks made of one colour, of pixels and of characters have none).
    soft: bool,
}

impl Inks {
    pub fn of(mark: Color32, soft: bool) -> Self {
        let c = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
        if crate::look::luminance(mark) > 0.18 {
            Self { mark, accent: c(0x00da6d), lime: c(0x9dff00), mint: c(0x81ffe2), flash: Color32::WHITE, soft }
        } else {
            // A dark mark is on a light ground: the greens as dark as they need to be seen there.
            Self { mark, accent: c(0x00924a), lime: c(0x568a00), mint: c(0x0a8a76), flash: Color32::BLACK, soft }
        }
    }
}

// ---------------------------------------------------------------------------------------------------- what they share

struct Piece {
    outlines: Vec<Vec<P>>,
    min: P,
    max: P,
}

impl Piece {
    fn centre(&self) -> P {
        [(self.min[0] + self.max[0]) * 0.5, (self.min[1] + self.max[1]) * 0.5]
    }

    fn size(&self) -> P {
        [self.max[0] - self.min[0], self.max[1] - self.min[1]]
    }

    /// How near `m` is to its middle: 1 there, 0 from `r` away on.
    fn near(&self, m: P, r: f32) -> f32 {
        let c = self.centre();
        clamp(1.0 - (m[0] - c[0]).hypot(m[1] - c[1]) / r)
    }
}

const N1: usize = 0;
const FOUR: usize = 1;
const N2: usize = 2;
const ZERO: usize = 3;

/// N, 4, N, 0.
fn pieces() -> &'static [Piece; 4] {
    static PIECES: OnceLock<[Piece; 4]> = OnceLock::new();
    PIECES.get_or_init(|| {
        [5..7, 7..9, 3..5, 0..3].map(|of| {
            let outlines: Vec<Vec<P>> = SHAPES[of].iter().map(|o| o.iter().map(|&(x, y)| [x, y]).collect()).collect();
            let all = || outlines.iter().flatten();
            let edge = |i: usize, f: fn(f32, f32) -> f32, from: f32| all().fold(from, |v, p| f(v, p[i]));
            let (min, max) = ([edge(0, f32::min, f32::MAX), edge(1, f32::min, f32::MAX)], [edge(0, f32::max, f32::MIN), edge(1, f32::max, f32::MIN)]);
            Piece { outlines, min, max }
        })
    })
}

fn moved(outlines: &[Vec<P>], f: impl Fn(P) -> P) -> Vec<Vec<P>> {
    outlines.iter().map(|o| o.iter().map(|p| f(*p)).collect()).collect()
}

fn clamp(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

fn lerp(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

/// How much of the time from `a` to `b` is over at `t`.
fn seg(t: f32, a: f32, b: f32) -> f32 {
    clamp((t - a) / (b - a))
}

fn mix(a: Color32, b: Color32, k: f32) -> Color32 {
    let v = |a: u8, b: u8| lerp(f32::from(a), f32::from(b), clamp(k)).round() as u8;
    Color32::from_rgb(v(a.r(), b.r()), v(a.g(), b.g()), v(a.b(), b.b()))
}

fn in2(x: f32) -> f32 {
    x * x
}

fn out2(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(2)
}

/// How far a hover is up: soon.
fn out3(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

fn in_out(x: f32) -> f32 {
    if x < 0.5 { 4.0 * x.powi(3) } else { 1.0 - (2.0 - 2.0 * x).powi(3) / 2.0 }
}

fn back(x: f32) -> f32 {
    let s = 1.7;
    1.0 + (s + 1.0) * (x - 1.0).powi(3) + s * (x - 1.0).powi(2)
}

/// Settles on 1 at 1, having swung `hz` times, the less the larger `damp`.
fn spring(x: f32, hz: f32, damp: f32) -> f32 {
    if x >= 1.0 {
        1.0
    } else if x <= 0.0 {
        0.0
    } else {
        1.0 - (-damp * x).exp() * (2.0 * PI * hz * x).cos() * (1.0 - x)
    }
}

fn whole(s: &mut Sheet, inks: &Inks, alpha: f32) {
    for p in pieces() {
        s.fill(&p.outlines, inks.mark, alpha);
    }
}

// ---------------------------------------------------------------------------------------------------- Departures

/// The cards each glyph turns through before its own.
const CARDS: [&[usize]; 4] = [&[ZERO, FOUR, N2], &[N1, ZERO, N2, ZERO], &[FOUR, ZERO, N1, FOUR, ZERO], &[N1, FOUR, N2, FOUR, N1, FOUR]];
/// Under the pointer the board turns once in this long (seconds), and how much later each glyph starts.
const TURN: f32 = 2.6;
const LATE: [f32; 4] = [0.0, 0.07, 0.14, 0.21];

/// The half of `outlines` over the line at `y`, or under it.
fn half(outlines: &[Vec<P>], y: f32, low: bool) -> Vec<Vec<P>> {
    let inside = |p: P| if low { p[1] >= y } else { p[1] <= y };
    outlines
        .iter()
        .map(|o| {
            let mut out = Vec::with_capacity(o.len() + 4);
            for (i, &a) in o.iter().enumerate() {
                let b = o[(i + 1) % o.len()];
                if inside(a) {
                    out.push(a);
                }
                if inside(a) != inside(b) {
                    out.push([lerp(a[0], b[0], (y - a[1]) / (b[1] - a[1])), y]);
                }
            }
            out
        })
        .collect()
}

/// The place of glyph `at` going from one card to the next, `x` of the way.
fn flap(s: &mut Sheet, inks: &Inks, at: usize, [from, to]: [Option<usize>; 2], x: f32, [c0, c1]: [Color32; 2]) {
    let p = &pieces()[at];
    let ([cx, cy], [w, h]) = (p.centre(), p.size());
    let card = |q: usize, low: bool, turned: f32| {
        let q = &pieces()[q];
        let ([qx, qy], [qw, qh]) = (q.centre(), q.size());
        let put = moved(&q.outlines, |[x, y]| [cx + (x - qx) * w / qw, cy + (y - qy) * h / qh]);
        moved(&half(&put, cy, low), |[x, y]| [x, cy + (y - cy) * turned])
    };
    if let Some(to) = to {
        s.fill(&card(to, false, 1.0), c1, 1.0);
    }
    if let Some(from) = from {
        s.fill(&card(from, true, 1.0), c0, 1.0);
    }
    let c = (x * PI).cos();
    let turned = c.abs().max(0.001);
    match (from, to) {
        (Some(from), _) if c > 0.0 => s.fill(&card(from, false, turned), mix(c0, Color32::from_rgb(0x4a, 0x54, 0x4f), 1.0 - c), 1.0),
        (_, Some(to)) if c <= 0.0 => s.fill(&card(to, true, turned), mix(c1, inks.flash, 1.0 + c), 1.0),
        _ => {}
    }
    // The slit between the two halves.
    s.cut([p.min[0] - 6.0, cy - 5.0], [p.max[0] + 6.0, cy + 5.0]);
}

/// The place of glyph `at` turning through `cards` to its own, `x` cards on; from nothing with `first`, else from its own.
fn run(s: &mut Sheet, inks: &Inks, at: usize, cards: &[usize], x: f32, first: bool) {
    let last = cards.len() + 1;
    if x >= last as f32 {
        return s.fill(&pieces()[at].outlines, inks.mark, 1.0);
    }
    let card = |j: usize| match j {
        0 => (!first).then_some(at),
        j if j == last => Some(at),
        j => Some(cards[j - 1]),
    };
    let ink = |j: usize| if j == last || (j == 0 && !first) { inks.mark } else { [inks.accent, inks.mint, inks.lime][j % 3] };
    let i = (x.max(0.0) as usize).min(last - 1);
    flap(s, inks, at, [card(i), card(i + 1)], in2(x - i as f32), [ink(i), ink(i + 1)]);
}

fn departures_opening(s: &mut Sheet, inks: &Inks, t: f32) {
    for (i, cards) in CARDS.iter().enumerate() {
        let x = seg(t, i as f32 * 0.05, 0.72 + i as f32 * 0.2);
        run(s, inks, i, cards, (cards.len() + 1) as f32 * (1.0 - (1.0 - x).powf(1.5)), true);
    }
}

fn departures_hover(s: &mut Sheet, inks: &Inks, t: f32, k: f32) {
    for (i, cards) in CARDS.iter().enumerate() {
        let u = t % TURN - LATE[i];
        if u > 0.0 && u < 0.6 {
            run(s, inks, i, &cards[..2], u / 0.2, false);
        } else {
            s.fill(&pieces()[i].outlines, inks.mark, 1.0);
        }
    }
    // Over the mark while it comes and goes.
    if k < 1.0 {
        s.fade(out3(k));
        whole(s, inks, 1.0 - k.powi(3));
    }
}

// ---------------------------------------------------------------------------------------------------- City block

/// A block between `outlines` and themselves moved by `by`, its top in the mark's colour.
fn block(s: &mut Sheet, inks: &Inks, outlines: &[Vec<P>], by: P, alpha: f32) {
    let deep = Color32::from_rgb(0x04, 0x49, 0x2a);
    // (A block without height has no sides, and no line of theirs round the mark.)
    let seam = by[0].hypot(by[1]).min(2.0);
    for o in outlines.iter().filter(|_| seam > 0.0) {
        for (i, &a) in o.iter().enumerate() {
            let b = o[(i + 1) % o.len()];
            let (nx, ny) = (b[1] - a[1], a[0] - b[0]);
            let l = nx.hypot(ny);
            let l = if l == 0.0 { 1.0 } else { l };
            let lit = 0.5 + 0.5 * (nx * 0.5 - ny * 0.86) / l;
            s.side([a, b, [b[0] + by[0], b[1] + by[1]], [a[0] + by[0], a[1] + by[1]]], mix(deep, inks.accent, lit), seam, alpha);
        }
    }
    s.fill(outlines, inks.mark, alpha);
}

fn city_opening(s: &mut Sheet, inks: &Inks, t: f32) {
    // The camera climbs: from the side to straight above.
    let c = in_out(seg(t, 0.72, 1.42));
    let z = lerp(0.7, 1.0, c);
    let m = [lerp(0.82, 1.0, c) * z, lerp(0.46, 0.0, c) * z, lerp(-0.82, 0.0, c) * z, lerp(0.46, 1.0, c) * z];
    for (i, p) in pieces().iter().enumerate() {
        let a = i as f32 * 0.11;
        let x = seg(t, a, a + 0.32);
        if x <= 0.0 {
            continue;
        }
        let drop = 420.0 * (1.0 - in2(x));
        let hit = seg(t, a + 0.32, a + 0.62);
        let landed = if x >= 1.0 { -1.0 } else { 0.0 };
        let tall = [150.0, 230.0, 110.0, 190.0][i] * (1.0 + 0.35 * (hit * 9.0).sin() * (1.0 - hit) * landed) * (1.0 - in_out(seg(t, 0.8, 1.42)));
        let top = moved(&p.outlines, |[x, y]| {
            let (x, y) = (x - 470.0, y - 411.0);
            [470.0 + x * m[0] + y * m[2], 411.0 + x * m[1] + y * m[3] - drop - tall]
        });
        block(s, inks, &top, [0.0, tall], clamp(x * 3.0));
    }
}

fn city_hover(s: &mut Sheet, inks: &Inks, t: f32, k: f32, m: P) {
    let up = out3(k) * spring(clamp(t / 0.8), 1.4, 5.0);
    let (dx, dy) = (((m[0] - 470.0) / 470.0).clamp(-1.3, 1.3), ((m[1] - 411.0) / 411.0).clamp(-1.3, 1.3));
    let mut order: Vec<&Piece> = pieces().iter().collect();
    order.sort_by(|a, b| a.near(m, 900.0).total_cmp(&b.near(m, 900.0)));
    for p in order {
        let h = up * (60.0 + 95.0 * p.near(m, 640.0));
        let at = [dx * h * 0.45, dy * h * 0.45 - h * 0.2];
        block(s, inks, &moved(&p.outlines, |[x, y]| [x + at[0], y + at[1]]), [-dx * h, (0.75 - dy) * h * 0.8], 1.0);
    }
}

// ---------------------------------------------------------------------------------------------------- In one go

/// The pen's way through each glyph.
const STROKES: [&[&[P]]; 4] = [
    &[&[[41.0, 380.0], [41.0, 25.0], [130.0, 25.0], [372.0, 372.0]], &[[380.0, 175.0], [380.0, -5.0]]],
    &[&[[792.0, 380.0], [792.0, 41.0], [640.0, 41.0], [555.0, 150.0], [555.0, 286.0], [955.0, 286.0]]],
    &[&[[41.0, 835.0], [41.0, 480.0], [130.0, 480.0], [372.0, 827.0]], &[[380.0, 630.0], [380.0, 450.0]]],
    &[&[[555.0, 455.0], [555.0, 780.0], [898.0, 780.0], [898.0, 492.0], [560.0, 492.0]], &[[590.0, 688.0], [870.0, 612.0]]],
];
const PEN: f32 = 176.0;

fn along(a: P, b: P) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

fn length(line: &[P]) -> f32 {
    line.windows(2).map(|w| along(w[0], w[1])).sum()
}

/// What of `line` lies between `from` and `to` along it.
fn part(line: &[P], from: f32, to: f32) -> Vec<P> {
    let mut out: Vec<P> = Vec::with_capacity(line.len());
    let mut at = 0.0;
    for w in line.windows(2) {
        let l = along(w[0], w[1]);
        let on = |d: f32| [lerp(w[0][0], w[1][0], (d - at) / l), lerp(w[0][1], w[1][1], (d - at) / l)];
        if from < at + l && to > at {
            if out.is_empty() {
                out.push(on(from.max(at)));
            }
            out.push(on(to.min(at + l)));
        }
        at += l;
    }
    out
}

/// Glyph `i` as the pen wrote it between two lengths along its way.
fn written(s: &mut Sheet, i: usize, from: f32, to: f32, ink: [Color32; 2], alpha: f32) {
    let mut at = 0.0;
    for line in STROKES[i] {
        let l = length(line);
        let (a, b) = ((from - at).max(0.0), (to - at).min(l));
        at += l;
        if b > a {
            s.pen(&part(line, a, b), PEN, ink, alpha);
        }
    }
}

fn pen_opening(s: &mut Sheet, inks: &Inks, t: f32) {
    for (i, p) in pieces().iter().enumerate() {
        let all: f32 = STROKES[i].iter().map(|l| length(l)).sum();
        let a = i as f32 * 0.17;
        let (wet, dry) = (out2(seg(t, a, a + 0.66)), in_out(seg(t, a + 0.12, a + 0.86)));
        // (Dry, it is the mark's own glyph: its soft edge is not laid three times over.)
        if dry >= 1.0 {
            s.fill(&p.outlines, inks.mark, 1.0);
            continue;
        }
        written(s, i, 0.0, all * wet * 1.03, [inks.lime, inks.mint], 1.0);
        written(s, i, 0.0, all * dry * 1.03, [inks.mark; 2], 1.0);
    }
}

fn pen_hover(s: &mut Sheet, inks: &Inks, t: f32, k: f32) {
    whole(s, inks, 1.0);
    for (i, line) in STROKES.iter().enumerate() {
        let all: f32 = line.iter().map(|l| length(l)).sum();
        let u = (t * 1.15 + 0.12 - i as f32 * 0.14) % 1.5;
        if u > 0.0 {
            written(s, i, all * in2(clamp(u / 1.1)) * 1.02, all * out2(clamp(u / 0.75)) * 1.02, [inks.lime, inks.mint], out3(k));
        }
    }
}

// ---------------------------------------------------------------------------------------------------- Typed

/// The key of a glyph, `up` over its place.
fn key(s: &mut Sheet, inks: &Inks, p: &Piece, up: f32, c: Color32, glow: f32, alpha: f32) {
    if up > 0.5 {
        for i in 1..=6 {
            let k = i as f32 / 6.0;
            let side = if i == 6 { Color32::from_rgb(0x03, 0x4a, 0x2a) } else { mix(Color32::from_rgb(0x0b, 0x8f, 0x50), Color32::from_rgb(0x04, 0x52, 0x32), k) };
            s.fill(&moved(&p.outlines, |[x, y]| [x, y - up + up * k]), side, alpha);
        }
    }
    let top = moved(&p.outlines, |[x, y]| [x, y - up]);
    if glow > 0.0 && inks.soft {
        s.glow(&top, inks.accent, 140.0 * glow, alpha);
    }
    s.fill(&top, c, alpha);
}

fn typed_opening(s: &mut Sheet, inks: &Inks, t: f32) {
    let there = back(seg(t, 0.0, 0.16));
    for (i, p) in pieces().iter().enumerate() {
        let u = t - (0.16 + i as f32 * 0.19);
        let again = seg(u, 0.05, 0.3);
        let up = if u < 0.0 { 64.0 * there * (1.0 - in2(seg(u, -0.07, 0.0))) } else { 34.0 * (PI * again).sin() * (1.0 - again) };
        let lit = clamp(u / 0.05);
        let c = mix(Color32::from_rgb(0x26, 0x34, 0x2d), mix(inks.lime, inks.mark, seg(u, 0.08, 0.4)), lit);
        key(s, inks, p, up, c, lit * (1.0 - seg(u, 0.0, 0.45)) * 1.2, there.clamp(0.0, 1.0));
    }
}

fn typed_hover(s: &mut Sheet, inks: &Inks, t: f32, k: f32, m: P) {
    let up = out3(k);
    let mut best = 0;
    for i in 1..4 {
        if pieces()[i].near(m, 2000.0) >= pieces()[best].near(m, 2000.0) {
            best = i;
        }
    }
    for (i, p) in pieces().iter().enumerate() {
        let n = clamp((p.near(m, 640.0) - 0.45) * 3.0);
        let r = spring(clamp((t - i as f32 * 0.04) / 0.5), 1.4, 5.0);
        key(s, inks, p, up * r * 66.0 * (1.0 - n), mix(inks.mark, inks.accent, up * n), if i == best { up * n * 0.7 } else { 0.0 }, 1.0);
    }
}
