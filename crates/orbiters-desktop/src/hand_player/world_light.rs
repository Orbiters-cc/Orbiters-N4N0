//! The world's light on the hand player's video (contracts `Docs/n4n0.md`, The world's light on the card).
//!
//! The avatar's card says the light it stands in on eight flat patches: what the world reflects at four places, the light that
//! falls on the screen, the strongest light's direction and colour, and three greys. The greys, with the card's white and dark,
//! say how the world recolours its picture (grading, exposure, film curve): the other patches are read through that, and the
//! video is drawn through it, dimmed and with a satin sheen as a screen standing there would be.
//!
//! - [`read`]: the patches on a picture of the game's window, or that the card has none (one made before them).
//! - [`WorldLight`]: the light followed over time: smoothed, held a while when it cannot be read, then let go.
//! - [`Look`]: what it makes of one picture. Each pixel by itself, nothing resized, the rounding dithered
//!   ([`super::recolour`] paints the pictures with it).
//!
//! Colours are linear light unless a name says shown (sRGB, as on the picture).

use std::time::{Duration, Instant};

type Rgb = [f32; 3];

const LUMA: Rgb = [0.213, 0.715, 0.072];
/// The card's greys, linear: its dark, the three on their patch, its white.
const GREYS: [f32; 5] = [0.0037, 0.045, 0.15, 0.35, 0.745];
/// The patches: the first one's left side, how far apart they are (across), and their middle from the top and from the bottom.
const LEFT: f32 = 0.11;
const APART: f32 = 0.195;
const TOP: f32 = 0.07;
const BOTTOM: f32 = 0.93;
/// A card smaller than this on the picture (its height and its width, in pixels) has patches too small to read.
const LEAST_PX: [f32; 2] = [60.0, 70.0];
/// How much of the way to a screen lit by the world the sheen goes (owner's choice: half).
const SHEEN: f32 = 0.5;
/// The sheen never lifts the picture's black above this: a dark scene and its subtitles stay readable.
const MOST_SHEEN: f32 = 0.04;
/// The least and the most a middle grey may become, as a share of itself: a film stays pleasant to watch in the darkest world.
const MID_LIMITS: [f32; 2] = [0.62, 1.35];
/// The video's level with no light at all, against full light.
const DARKEST: f32 = 0.65;

/// Two smoothing steps of this each: about half a second behind, and club lights do not come through.
const SMOOTH_S: f32 = 0.25;
/// The last good light is held this long unread, then let go over [`EASE`].
const HOLD: Duration = Duration::from_millis(2000);
const EASE_S: f32 = 1.5;
/// How long the look takes to come on.
const COME_S: f32 = 0.5;
/// This many readings in a row say that the card has no patches.
const PLAIN_AFTER: u32 = 4;

fn luma(c: Rgb) -> f32 {
    c.iter().zip(LUMA).map(|(a, b)| a * b).sum()
}

fn to_linear(s: f32) -> f32 {
    if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
}

fn to_shown(l: f32) -> f32 {
    let l = l.clamp(0.0, 1.0);
    if l <= 0.0031308 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 }
}

/// The light at the card, as its patches say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// How the picture shows [`GREYS`].
    pub greys: [Rgb; 5],
    /// The light falling on the screen.
    pub falls: Rgb,
    /// Where the strongest light is, from the card (right, up, out of its face), and its colour (none: black).
    pub toward: [f32; 3],
    pub strongest: Rgb,
    /// What the world reflects at the top left, top right, bottom left and bottom right.
    pub around: [Rgb; 4],
}

/// What a look at a card says of its light.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Seen {
    /// Not to be read here: too small, blurred, from the side, or something lies over it.
    #[default]
    Nothing,
    /// The card has no patches.
    Plain,
    Light(Light),
}

/// A smooth curve through the greys that never turns back (monotone cubic), the squares' roots across, shown values up.
struct Curve {
    x: [f32; 5],
    y: [f32; 5],
    slope: [f32; 5],
}

impl Curve {
    fn new(shown: [f32; 5]) -> Self {
        let x = GREYS.map(f32::sqrt);
        let mut y = shown;
        for i in 1..5 {
            y[i] = y[i].max(y[i - 1] + 1e-5);
        }
        let h: [f32; 4] = std::array::from_fn(|i| x[i + 1] - x[i]);
        let d: [f32; 4] = std::array::from_fn(|i| (y[i + 1] - y[i]) / h[i]);
        let mut slope = [d[0], 0.0, 0.0, 0.0, d[3]];
        for i in 1..4 {
            let (a, b) = (2.0 * h[i] + h[i - 1], h[i] + 2.0 * h[i - 1]);
            slope[i] = (a + b) / (a / d[i - 1] + b / d[i]);
        }
        Self { x, y, slope }
    }

    /// How `linear` shows.
    fn at(&self, linear: f32) -> f32 {
        let t = linear.max(0.0).sqrt();
        if t >= self.x[4] {
            return (self.y[4] + (t - self.x[4]) * self.slope[4] * 0.8).min(1.0);
        }
        if t <= self.x[0] {
            return (self.y[0] + (t - self.x[0]) * self.slope[0]).max(0.0);
        }
        let i = self.x.iter().rposition(|x| *x <= t).unwrap_or(0).min(3);
        let h = self.x[i + 1] - self.x[i];
        let u = (t - self.x[i]) / h;
        let v = 1.0 - u;
        self.y[i] * (1.0 + 2.0 * u) * v * v + h * self.slope[i] * u * v * v + self.y[i + 1] * u * u * (3.0 - 2.0 * u) + h * self.slope[i + 1] * u * u * (u - 1.0)
    }

    /// What shows as `shown`.
    fn back(&self, shown: f32) -> f32 {
        let (mut low, mut high) = (0.0f32, GREYS[4]);
        for _ in 0..16 {
            let mid = (low + high) / 2.0;
            if self.at(mid) < shown { low = mid } else { high = mid }
        }
        (low + high) / 2.0
    }
}

/// A light's strength as a patch carries it, and back.
fn decoded(patch: f32) -> f32 {
    let t = ((patch - 0.03) / 0.55).clamp(0.0, 0.975);
    t * t / (1.0 - t * t)
}

/// The unit square onto `corners` (top left, top right, bottom right, bottom left).
fn onto(corners: [[f32; 2]; 4]) -> impl Fn(f32, f32) -> [f32; 2] {
    let [[x0, y0], [x1, y1], [x2, y2], [x3, y3]] = corners;
    let (dx1, dx2, dx3) = (x1 - x2, x3 - x2, x0 - x1 + x2 - x3);
    let (dy1, dy2, dy3) = (y1 - y2, y3 - y2, y0 - y1 + y2 - y3);
    let det = dx1 * dy2 - dx2 * dy1;
    let (g, h) = ((dx3 * dy2 - dx2 * dy3) / det, (dx1 * dy3 - dx3 * dy1) / det);
    move |u, v| {
        let w = g * u + h * v + 1.0;
        [((x1 - x0 + g * x1) * u + (x3 - x0 + h * x3) * v + x0) / w, ((y1 - y0 + g * y1) * u + (y3 - y0 + h * y3) * v + y0) / w]
    }
}

/// The light patches of the card at `corners` (pixels: top left, top right, bottom right, bottom left) on a BGRA picture.
pub fn read(bgra: &[u8], width: usize, height: usize, stride: usize, corners: [[f32; 2]; 4]) -> Seen {
    let fits = stride >= width * 4 && height > 0 && (height - 1).checked_mul(stride).and_then(|n| n.checked_add(width * 4)).is_some_and(|n| n <= bgra.len());
    let side = |a: usize, b: usize| (corners[a][0] - corners[b][0]).hypot(corners[a][1] - corners[b][1]);
    let (tall, wide) = (side(0, 3).min(side(1, 2)), side(0, 1).min(side(3, 2)));
    if !fits || !(tall >= LEAST_PX[0] && wide >= LEAST_PX[1]) {
        return Seen::Nothing;
    }
    let place = onto(corners);
    // The middle value of a spot around (u, v) in each channel, and how far its values spread; none off the picture.
    let spot = |u: f32, v: f32, du: f32, dv: f32| -> Option<(Rgb, f32)> {
        let mut values = [[0u8; 35]; 3];
        for i in 0..35 {
            let [x, y] = place(u + du * ((i % 7) as f32 / 3.0 - 1.0), v + dv * ((i / 7) as f32 / 2.0 - 1.0));
            if !(x >= 0.0 && y >= 0.0 && x < width as f32 && y < height as f32) {
                return None;
            }
            let at = y as usize * stride + x as usize * 4;
            for (c, values) in values.iter_mut().enumerate() {
                values[i] = bgra[at + 2 - c];
            }
        }
        let mut spread = 0u8;
        for v in &mut values {
            v.sort_unstable();
            spread = spread.max(v[31] - v[3]);
        }
        Some((values.map(|v| f32::from(v[17]) / 255.0), f32::from(spread) / 255.0))
    };
    let middle = |i: usize| LEFT + APART * (i as f32 + 0.5);
    let mut uneven = 0.0f32;
    let mut flat = |u, v, du, dv| {
        let (c, spread) = spot(u, v, du, dv)?;
        uneven = uneven.max(spread);
        Some(c)
    };
    let all = (|| {
        // The card's white between the strips and the tag, and the tag's dark ring.
        let white = [[0.30, 0.165], [0.76, 0.165], [0.30, 0.835], [0.76, 0.835]].map(|[u, v]| flat(u, v, 0.02, 0.008));
        let [Some(a), Some(b), Some(c), Some(d)] = white else { return None };
        let cell = |x: f32, y: f32| (0.115 + 0.32625 * (x + 0.5) / 7.0, 0.21 + 0.58 * (y + 0.5) / 7.0);
        let dark = [(0.0, 1.5), (0.0, 4.5), (6.0, 1.5), (6.0, 4.5)].map(|(x, y)| { let (u, v) = cell(x, y); flat(u, v, 0.01, 0.02) });
        let [Some(e), Some(f), Some(g), Some(h)] = dark else { return None };
        let grey = [0.81, 0.50, 0.17].map(|part| flat(LEFT + APART * (2.0 + part), TOP, 0.016, 0.018));
        let [Some(low), Some(mid), Some(high)] = grey else { return None };
        let mean = |s: [Rgb; 4]| std::array::from_fn::<f32, 3, _>(|c| s.iter().map(|p| p[c]).sum::<f32>() / 4.0);
        let patches = [(0, TOP), (1, TOP), (3, TOP), (0, BOTTOM), (1, BOTTOM), (2, BOTTOM), (3, BOTTOM)].map(|(i, v)| flat(middle(i), v, 0.06, 0.018));
        Some(([a, b, c, d], [mean([e, f, g, h]), low, mid, high, mean([a, b, c, d])], patches))
    })();
    let Some((whites, greys, patches)) = all else { return Seen::Nothing };
    let [reflected0, falls, reflected1, reflected2, toward, strongest, reflected3] = patches;
    let (Some(r0), Some(falls), Some(r1), Some(r2), Some(toward), Some(strongest), Some(r3)) = (reflected0, falls, reflected1, reflected2, toward, strongest, reflected3) else { return Seen::Nothing };
    let steps = greys.map(luma);
    let white = steps[4];
    // A hand, a name or a shadow over the card, or marks taken where there is none.
    if white - steps[0] < 0.15 || uneven > 0.14 || whites.iter().any(|w| (luma(*w) - white).abs() > 0.06) {
        return Seen::Nothing;
    }
    if steps[1..4].iter().chain(&[luma(r0), luma(falls), luma(strongest), luma(r3)]).all(|s| (s - white).abs() < 0.04) {
        return Seen::Plain;
    }
    let span = white - steps[0];
    if steps[1] < steps[0] - 0.02 || steps[2] - steps[1] < span * 0.04 || steps[3] - steps[2] < span * 0.04 || white - steps[3] < span * 0.04 {
        return Seen::Nothing;
    }
    let curves: [Curve; 3] = std::array::from_fn(|c| Curve::new(greys.map(|g| g[c])));
    let back = |shown: Rgb| std::array::from_fn::<f32, 3, _>(|c| curves[c].back(shown[c]));
    let light = |shown: Rgb| back(shown).map(decoded);
    let mut toward = back(toward).map(|v| (v - 0.05) / 0.6 * 2.0 - 1.0);
    let length = toward.iter().map(|v| v * v).sum::<f32>().sqrt();
    if !(0.6..1.6).contains(&length) {
        return Seen::Nothing;
    }
    toward = toward.map(|v| v / length);
    Seen::Light(Light { greys, falls: light(falls), toward, strongest: light(strongest), around: [r0, r1, r2, r3].map(light) })
}

/// The light as smoothed: strengths where equal steps look equal.
const PARTS: usize = 15 + 3 + 3 + 3 + 12;

impl Light {
    /// Whether a picture painted in this light would look different from one in `other`.
    pub fn differs(&self, other: &Self) -> bool {
        self.parts().iter().zip(other.parts()).any(|(a, b)| (a - b).abs() > 0.004)
    }

    fn parts(&self) -> [f32; PARTS] {
        let even = |v: f32| (v / (1.0 + v)).sqrt();
        let mut out = [0.0; PARTS];
        let values = self.greys.iter().flatten().copied()
            .chain(self.falls.map(even))
            .chain(self.strongest.map(even))
            .chain(self.toward)
            .chain(self.around.iter().flatten().map(|v| even(*v)));
        for (o, v) in out.iter_mut().zip(values) {
            *o = v;
        }
        out
    }

    fn of(parts: &[f32; PARTS]) -> Self {
        let back = |v: f32| { let q = (v * v).min(0.98); q / (1.0 - q) };
        let three = |i: usize| [parts[i], parts[i + 1], parts[i + 2]];
        let toward = three(21);
        let length = toward.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-3);
        Self {
            greys: std::array::from_fn(|i| three(i * 3)),
            falls: three(15).map(back),
            strongest: three(18).map(back),
            toward: toward.map(|v| v / length),
            around: std::array::from_fn(|i| three(24 + i * 3).map(back)),
        }
    }
}

/// The light at one screen, followed.
pub struct WorldLight {
    /// The last good reading, when it was made, and the two smoothing steps after it.
    read: Option<([f32; PARTS], Instant)>,
    steps: [[f32; PARTS]; 2],
    /// How much of the look shows, 0 to 1.
    amount: f32,
    plain: u32,
    last_look: Option<Instant>,
    turned: Option<Instant>,
}

impl Default for WorldLight {
    fn default() -> Self {
        Self { read: None, steps: [[0.0; PARTS]; 2], amount: 0.0, plain: 0, last_look: None, turned: None }
    }
}

impl WorldLight {
    /// What a look at the card said, made at `at`; one already told changes nothing.
    pub fn seen(&mut self, at: Instant, seen: &Seen) {
        if self.last_look.is_some_and(|t| at <= t) {
            return;
        }
        self.last_look = Some(at);
        match seen {
            Seen::Nothing => {}
            Seen::Plain => {
                self.plain += 1;
                if self.plain >= PLAIN_AFTER {
                    self.read = None;
                }
            }
            Seen::Light(light) => {
                self.plain = 0;
                let parts = light.parts();
                if self.amount == 0.0 {
                    self.steps = [parts; 2];
                }
                self.read = Some((parts, at));
            }
        }
    }

    /// The card has patches, whether they can be read now or not: the light around it on the picture is not used for its tint.
    pub fn has_patches(&self) -> bool {
        self.read.is_some()
    }

    /// Moves on to `now`; `on`: the person wants the video in the world's light.
    pub fn turn(&mut self, now: Instant, on: bool) {
        let dt = self.turned.replace(now).map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32().min(0.25));
        if !on {
            self.amount = 0.0;
            return;
        }
        let good = self.read.is_some_and(|(_, at)| now.saturating_duration_since(at) < HOLD);
        self.amount = if good { (self.amount + dt / COME_S).min(1.0) } else { (self.amount - dt / EASE_S).max(0.0) };
        if let Some((read, _)) = &self.read {
            let share = 1.0 - (-dt / SMOOTH_S).exp();
            for i in 0..PARTS {
                self.steps[0][i] += (read[i] - self.steps[0][i]) * share;
                self.steps[1][i] += (self.steps[0][i] - self.steps[1][i]) * share;
            }
        }
    }

    /// The light now and how much of it shows; none: the video as it is.
    pub fn now(&self) -> Option<(Light, f32)> {
        (self.amount > 0.0).then(|| (Light::of(&self.steps[1]), self.amount))
    }
}

/// The finest step of a level inside a [`Look`]: 14 bits, finer than what 8 shown bits tell apart in the dark.
const LEVELS: usize = 1 << 14;
/// The brightest level, against the video's white: the sheen on white has room.
const BRIGHTEST: f32 = 1.07;
/// The sheen's nodes across and down.
const NODES: [usize; 2] = [33, 19];

/// What the light makes of one picture.
#[derive(Clone, PartialEq)]
pub struct Look {
    /// A shown value as a level, for each channel.
    level: Vec<u16>,
    /// A level with its sheen as a shown value, in 256ths, for each channel.
    shown: [Vec<u16>; 3],
    /// The sheen at the nodes, in 256ths of a level.
    sheen: Vec<[i32; 3]>,
}

impl Look {
    /// `amount` of `light` on a screen `width` meters wide whose viewer's eye is at `eye` in its frame (right, up, out of its
    /// face, from its middle).
    pub fn new(light: &Light, amount: f32, width: f32, eye: [f32; 3]) -> Self {
        let curves: [Curve; 3] = std::array::from_fn(|c| Curve::new(light.greys.map(|g| g[c])));
        let falls = luma(light.falls);
        let gain = DARKEST + (1.0 - DARKEST) * falls / (falls + 0.25);
        const MID: f32 = 0.18;
        // How bright a middle grey is with this much of the look.
        let mid = |amount: f32| {
            let shown: Rgb = std::array::from_fn(|c| to_linear(to_shown(MID) + (curves[c].at(MID * gain) - to_shown(MID)) * amount));
            luma(shown) / MID
        };
        let mut amount = amount.clamp(0.0, 1.0);
        if !(MID_LIMITS[0]..=MID_LIMITS[1]).contains(&mid(amount)) {
            let (mut low, mut high) = (0.0f32, amount);
            for _ in 0..12 {
                let half = (low + high) / 2.0;
                if (MID_LIMITS[0]..=MID_LIMITS[1]).contains(&mid(half)) { low = half } else { high = half }
            }
            amount = low;
        }
        let top = (LEVELS - 1) as f32 / BRIGHTEST;
        let level = (0..256).map(|v| (to_linear(v as f32 / 255.0) * top).round() as u16).collect();
        // The curve is smooth: worked out at some levels, closer together in the dark, and drawn straight between them.
        let shown = std::array::from_fn(|c| {
            const KNOTS: usize = 512;
            let at = |k: usize| BRIGHTEST * (k as f32 / KNOTS as f32).powi(2);
            let value = |l: f32| {
                let plain = to_shown(l);
                ((plain + (curves[c].at(l * gain) - plain) * amount).clamp(0.0, 1.0) * 255.0 * 256.0) as f32
            };
            let mut out = Vec::with_capacity(LEVELS);
            let (mut k, mut a, mut b) = (0, value(0.0), value(at(1)));
            for i in 0..LEVELS {
                let l = i as f32 / top;
                while k + 1 < KNOTS && l > at(k + 1) {
                    k += 1;
                    a = b;
                    b = value(at(k + 1));
                }
                out.push((a + (b - a) * ((l - at(k)) / (at(k + 1) - at(k))).clamp(0.0, 1.0)).round() as u16);
            }
            out
        });
        let tall = width * 9.0 / 16.0;
        let sheen = (0..NODES[0] * NODES[1]).map(|n| {
            let (u, v) = ((n % NODES[0]) as f32 / (NODES[0] - 1) as f32, (n / NODES[0]) as f32 / (NODES[1] - 1) as f32);
            let view = [eye[0] - (u - 0.5) * width, eye[1] - (0.5 - v) * tall, eye[2].max(0.02)];
            let sheen = sheen_at(light, u, v, view);
            sheen.map(|s| {
                let s = s * SHEEN;
                // Rounded off towards its most, then as a level before the dimming the curve does.
                (MOST_SHEEN * s / (MOST_SHEEN + s) * amount / gain * top * 256.0).round() as i32
            })
        }).collect();
        Self { level, shown, sheen }
    }

    /// `rgba` in this light, into `out`.
    pub fn paint(&self, rgba: &[u8], width: usize, height: usize, out: &mut Vec<u8>) {
        out.resize(rgba.len(), 0);
        if width == 0 || height == 0 || rgba.len() != width * height * 4 {
            out.copy_from_slice(rgba);
            return;
        }
        let [across, down] = NODES;
        for (y, (from, to)) in rgba.chunks_exact(width * 4).zip(out.chunks_exact_mut(width * 4)).enumerate() {
            let v = y * (down - 1) * 256 / height.max(1);
            let (row, part) = (v / 256, (v % 256) as i32);
            let node = |x: usize| -> [i32; 3] {
                let (a, b) = (self.sheen[row * across + x], self.sheen[(row + 1).min(down - 1) * across + x]);
                std::array::from_fn(|c| a[c] + (b[c] - a[c]) * part / 256)
            };
            for x in 0..across - 1 {
                let (start, end) = (x * width / (across - 1), (x + 1) * width / (across - 1));
                if start == end {
                    continue;
                }
                let (mut sheen, next) = (node(x), node(x + 1));
                let step: [i32; 3] = std::array::from_fn(|c| (next[c] - sheen[c]) / (end - start) as i32);
                for (i, (p, q)) in from[start * 4..end * 4].chunks_exact(4).zip(to[start * 4..end * 4].chunks_exact_mut(4)).enumerate() {
                    let dither = u32::from(DITHER[y & 7][(start + i) & 7]);
                    for c in 0..3 {
                        let level = (usize::from(self.level[usize::from(p[c])]) + (sheen[c] >> 8) as usize).min(LEVELS - 1);
                        q[c] = ((u32::from(self.shown[c][level]) + dither) >> 8).min(255) as u8;
                        sheen[c] += step[c];
                    }
                    q[3] = p[3];
                }
            }
        }
    }
}

/// An ordered 8 x 8 pattern, in 256ths of a step: what lies between two shown values is a mix of them, never a band.
const DITHER: [[u8; 8]; 8] = {
    let mut out = [[0u8; 8]; 8];
    let mut y = 0;
    while y < 8 {
        let mut x = 0;
        while x < 8 {
            let (a, b) = (x ^ y, y);
            let mut v = 0;
            let mut bit = 0;
            while bit < 3 {
                v |= ((a >> bit) & 1) << (5 - 2 * bit);
                v |= ((b >> bit) & 1) << (4 - 2 * bit);
                bit += 1;
            }
            out[y][x] = (v * 4 + 2) as u8;
            x += 1;
        }
        y += 1;
    }
    out
};

/// The world's sheen at (`u`, `v`) of a satin screen, seen along `view` (from the screen to the eye).
fn sheen_at(light: &Light, u: f32, v: f32, view: [f32; 3]) -> Rgb {
    let unit = |a: [f32; 3]| { let l = a.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6); a.map(|x| x / l) };
    let view = unit(view);
    let fresnel = 0.04 + 0.96 * (1.0 - view[2].clamp(0.0, 1.0)).powi(5);
    // Between the four patches, which stand for the four corners.
    let (a, b) = (((u - LEFT - APART / 2.0) / (3.0 * APART)).clamp(0.0, 1.0), ((v - TOP) / (BOTTOM - TOP)).clamp(0.0, 1.0));
    let half = unit(std::array::from_fn(|i| view[i] + light.toward[i]));
    const ROUGH: f32 = 0.35 * 0.35 * 0.35 * 0.35;
    let spread = half[2].max(0.0).powi(2) * (ROUGH - 1.0) + 1.0;
    let glint = light.toward[2].max(0.0) * fresnel * ROUGH / (4.0 * spread * spread);
    std::array::from_fn(|c| {
        let [tl, tr, bl, br] = light.around.map(|r| r[c]);
        let around = (tl * (1.0 - a) + tr * a) * (1.0 - b) + (bl * (1.0 - a) + br * a) * b;
        around * fresnel + light.falls[c] * 0.02 + light.strongest[c] * glint
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CORNERS: [[f32; 2]; 4] = [[80.0, 60.0], [560.0, 84.0], [548.0, 330.0], [92.0, 344.0]];
    const PICTURE: [usize; 2] = [640, 400];

    fn evening() -> Light {
        Light {
            greys: GREYS.map(|g| [to_shown(g); 3]),
            falls: [1.2, 0.5, 0.1],
            toward: [0.36, 0.48, 0.8],
            strongest: [1.5, 0.75, 0.3],
            around: [[0.6, 0.3, 0.3], [1.2, 0.6, 0.4], [0.2, 0.2, 0.5], [0.05, 0.05, 0.1]],
        }
    }

    /// Even light of `falls`, the world's picture `times` as bright as its light.
    fn even(falls: f32, times: f32) -> Light {
        Light { greys: GREYS.map(|g| [to_shown(g * times); 3]), falls: [falls; 3], toward: [0.0, 0.0, 1.0], strongest: [0.0; 3], around: [[falls; 3]; 4] }
    }

    /// The card as the avatar draws it (contracts `Docs/n4n0.md`), linear; no light: one from before the patches.
    fn card(light: Option<&Light>, u: f32, v: f32) -> Rgb {
        let coded = |l: Rgb| l.map(|x| 0.03 + 0.55 * (x / (1.0 + x)).sqrt());
        let across = (u - 0.11) / 0.195;
        let (top, low) = ((0.035..0.105).contains(&v), (0.895..0.965).contains(&v));
        let part = across.rem_euclid(1.0);
        if let Some(l) = light.filter(|_| (top || low) && (0.0..4.0).contains(&across) && (0.025..0.975).contains(&part)) {
            return match (top, across as usize) {
                (true, 0) => coded(l.around[0]),
                (true, 1) => coded(l.falls),
                (true, 2) => [if part < 0.34 { 0.35 } else if part < 0.66 { 0.15 } else { 0.045 }; 3],
                (true, _) => coded(l.around[1]),
                (false, 0) => coded(l.around[2]),
                (false, 1) => l.toward.map(|d| 0.05 + 0.6 * (0.5 + 0.5 * d)),
                (false, 2) => coded(l.strongest),
                (false, _) => coded(l.around[3]),
            };
        }
        let tag = (0.115..0.44125).contains(&u) && (0.21..0.79).contains(&v);
        [if tag { GREYS[0] } else { GREYS[4] }; 3]
    }

    /// The card at [`CORNERS`] on a BGRA picture, recoloured by a world's `grade` (linear in and out).
    fn picture(light: Option<&Light>, grade: impl Fn(Rgb) -> Rgb) -> Vec<u8> {
        use super::super::quad5::Homography;
        let unit = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let back = Homography::from_points(&CORNERS.map(|c| c.map(f64::from)), &unit).unwrap();
        let mut out = Vec::new();
        for y in 0..PICTURE[1] {
            for x in 0..PICTURE[0] {
                let [u, v] = back.apply([x as f64 + 0.5, y as f64 + 0.5]).map(|p| p as f32);
                let inside = (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v);
                let [r, g, b] = grade(if inside { card(light, u, v) } else { [0.1; 3] }).map(|c| (to_shown(c) * 255.0).round() as u8);
                out.extend([b, g, r, 255]);
            }
        }
        out
    }

    fn look(bgra: &[u8]) -> Seen {
        read(bgra, PICTURE[0], PICTURE[1], PICTURE[0] * 4, CORNERS)
    }

    fn near(a: Rgb, b: Rgb, share: f32) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() <= b * share + 0.01)
    }

    #[test]
    fn the_light_is_read_from_the_card_whatever_the_world_makes_of_its_colours() {
        let light = evening();
        let warm = |c: Rgb| -> Rgb { std::array::from_fn(|i| { let v = c[i] * [1.0, 0.8, 0.6][i]; 1.2 * v / (v + 0.4) }) };
        for (name, seen) in [("as it is", look(&picture(Some(&light), |c| c))), ("warm", look(&picture(Some(&light), warm)))] {
            let Seen::Light(l) = seen else { panic!("{name}: {seen:?}") };
            assert!(near(l.falls, light.falls, 0.3), "{name}: {:?}", l.falls);
            assert!(near(l.strongest, light.strongest, 0.3), "{name}: {:?}", l.strongest);
            for (a, b) in l.around.iter().zip(light.around) {
                assert!(near(*a, b, 0.3), "{name}: {a:?} {b:?}");
            }
            assert!(l.toward.iter().zip(light.toward).map(|(a, b)| a * b).sum::<f32>() > 0.99, "{name}: {:?}", l.toward);
        }
    }

    /// Near as a strength, or as a patch carries it. The patch's own form is the one that counts in bright light: it squeezes
    /// every strength into one shown range, so a few of 255 steps on the picture are a large step of strength there, and it is
    /// the form [`Light::parts`] smooths. The look levels off the same way: 3.9 read for a red of 2.7 moves no channel of the
    /// video by more than 1 of 255 (3 of 255 if every patch were misread so), at its most on black.
    fn close(a: Rgb, b: Rgb) -> bool {
        let carried = |v: f32| (v / (1.0 + v)).sqrt();
        a.iter().zip(b).all(|(a, b)| (a - b).abs() <= b * 0.35 + 0.01 || (carried(*a) - carried(b)).abs() < 0.05)
    }

    /// The avatar's card as Unity drew it in two worlds, through their picture effects: found and read as in the headset.
    #[test]
    fn the_avatar_s_rendered_light_is_read() {
        use super::super::quad5::{find_near_or_far, Luma};
        for (png, falls, strongest, toward) in [
            (&include_bytes!("fixtures/light-sunset.png")[..], [2.713, 1.347, 0.751], [1.5, 0.75, 0.3], Some([-0.02, 0.089, 0.996])),
            (&include_bytes!("fixtures/light-night.png")[..], [0.058, 0.057, 0.083], [0.0; 3], None),
        ] {
            let png = image::load_from_memory(png).expect("a picture").to_rgba8();
            let (w, h) = (png.width() as usize, png.height() as usize);
            let found = find_near_or_far(&Luma::from_rgba(w, h, png.as_raw()), 4, 4);
            assert_eq!(found.len(), 1);
            let bgra: Vec<u8> = png.as_raw().chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
            let seen = read(&bgra, w, h, w * 4, found[0].corners());
            let Seen::Light(l) = seen else { panic!("{seen:?}") };
            assert!(close(l.falls, falls), "{:?} for {falls:?}", l.falls);
            assert!(close(l.strongest, strongest), "{:?} for {strongest:?}", l.strongest);
            if let Some(toward) = toward {
                assert!(l.toward.iter().zip(toward).map(|(a, b)| a * b).sum::<f32>() > 0.97, "{:?}", l.toward);
            }
        }
    }

    #[test]
    fn a_card_from_before_the_patches_is_plain_and_what_cannot_be_read_is_nothing() {
        let light = evening();
        let old = picture(None, |c| c);
        let new = picture(Some(&light), |c| c);
        assert_eq!(look(&old), Seen::Plain);
        assert_eq!(look(&picture(None, |c| c.map(|v| v * 0.4))), Seen::Plain, "in a darker world");
        // Too small to read, off the picture, no place at all, half a picture.
        let small = [[80.0, 60.0], [170.0, 60.0], [170.0, 110.0], [80.0, 110.0]];
        assert_eq!(read(&new, PICTURE[0], PICTURE[1], PICTURE[0] * 4, small), Seen::Nothing);
        assert_eq!(read(&new, PICTURE[0], PICTURE[1], PICTURE[0] * 4, CORNERS.map(|[x, y]| [x + 200.0, y])), Seen::Nothing);
        assert_eq!(read(&new, PICTURE[0], PICTURE[1], PICTURE[0] * 4, [[f32::NAN; 2]; 4]), Seen::Nothing);
        assert_eq!(read(&new[..new.len() / 2], PICTURE[0], PICTURE[1], PICTURE[0] * 4, CORNERS), Seen::Nothing);
        // A hand over the middle of a patch.
        let mut covered = new.clone();
        for y in 74..104 {
            for x in 262..286 {
                covered[(y * PICTURE[0] + x) * 4..][..3].copy_from_slice(&[20, 30, 60]);
            }
        }
        assert_eq!(look(&covered), Seen::Nothing);
    }

    /// Turns at 90 a second from `from` to `to` (in turns), a look every ninth one.
    fn turns(world: &mut WorldLight, start: Instant, from: u32, to: u32, mut look: impl FnMut(u32) -> Seen, mut after: impl FnMut(&WorldLight)) {
        for i in from..to {
            let now = start + Duration::from_secs_f64(f64::from(i) / 90.0);
            if i % 9 == 0 {
                world.seen(now, &look(i / 9));
            }
            world.turn(now, true);
            after(&*world);
        }
    }

    #[test]
    fn club_lights_do_not_flicker_and_a_change_comes_in_about_half_a_second() {
        let start = Instant::now();
        let mut world = WorldLight::default();
        let (red, blue) = (Light { falls: [1.0, 0.0, 0.0], ..evening() }, Light { falls: [0.0, 0.0, 1.0], ..evening() });
        turns(&mut world, start, 0, 270, |i| Seen::Light(if i % 2 == 0 { red } else { blue }), |_| {});
        // The light falling on the screen, as smoothed.
        let (mut least, mut most) = (f32::MAX, 0.0f32);
        turns(&mut world, start, 270, 900, |i| Seen::Light(if i % 2 == 0 { red } else { blue }), |w| {
            let v = w.now().unwrap().0.parts()[15];
            (least, most) = (least.min(v), most.max(v));
        });
        assert!(most - least < 0.04, "{least}..{most}");
        // The lights stay red: most of the way there after half a second and a bit, all of it soon after.
        let whole = red.parts()[15];
        turns(&mut world, start, 900, 945, |_| Seen::Light(red), |_| {});
        let half = (world.now().unwrap().0.parts()[15] - least) / (whole - least);
        assert!((0.4..0.85).contains(&half), "{half}");
        turns(&mut world, start, 945, 1080, |_| Seen::Light(red), |_| {});
        assert!(world.now().unwrap().0.parts()[15] > whole * 0.97);
    }

    #[test]
    fn unread_the_last_light_holds_then_eases_to_none() {
        let start = Instant::now();
        let mut world = WorldLight::default();
        turns(&mut world, start, 0, 90, |_| Seen::Light(evening()), |_| {});
        let (light, amount) = world.now().unwrap();
        assert_eq!(amount, 1.0);
        assert!(!light.differs(&evening()));
        // Last read 0.9 s in: held for two seconds, half gone 0.75 s later, then none.
        turns(&mut world, start, 90, 255, |_| Seen::Nothing, |_| {});
        assert!(world.now().is_some_and(|(l, a)| a == 1.0 && !l.differs(&evening())));
        turns(&mut world, start, 255, 329, |_| Seen::Nothing, |_| {});
        assert!(world.now().is_some_and(|(_, a)| (0.35..0.65).contains(&a)), "{:?}", world.now());
        turns(&mut world, start, 329, 405, |_| Seen::Nothing, |_| {});
        assert!(world.now().is_none());
        assert!(world.has_patches(), "no other tint comes back for a card that says its light");
        // An avatar without the patches in its place: today's tint again.
        turns(&mut world, start, 405, 495, |_| Seen::Plain, |_| {});
        assert!(!world.has_patches());
    }

    #[test]
    fn switched_off_it_is_none_at_once() {
        let start = Instant::now();
        let mut world = WorldLight::default();
        turns(&mut world, start, 0, 90, |_| Seen::Light(evening()), |_| {});
        assert!(world.now().is_some());
        world.turn(start + Duration::from_secs(1), false);
        assert!(world.now().is_none());
    }

    /// The mean of what a flat `value` becomes in the middle of the screen, 8 x 8 pixels, green.
    fn mean(look: &Look, value: u8) -> f32 {
        let (w, h) = (64, 36);
        let mut out = Vec::new();
        look.paint(&[value, value, value, 255].repeat(w * h), w, h, &mut out);
        assert_eq!(out.len(), w * h * 4);
        let mut sum = 0.0;
        for y in 16..24 {
            for x in 32..40 {
                sum += f32::from(out[(y * w + x) * 4 + 1]);
            }
        }
        sum / 64.0
    }

    #[test]
    fn every_shade_of_the_video_stays_apart_and_none_makes_a_band() {
        for light in [even(0.05, 0.5), even(0.4, 1.0), evening()] {
            let look = Look::new(&light, 1.0, 0.6, [0.1, 0.05, 0.7]);
            let means: Vec<f32> = (0..=255).map(|v| mean(&look, v)).collect();
            for v in 0..255 {
                let step = means[v + 1] - means[v];
                assert!(step >= 0.0 && (v < 8 || step > 0.0), "{v}: {step}");
                assert!(step < 2.5, "{v}: {step}");
            }
        }
    }

    #[test]
    fn a_film_stays_pleasant_in_the_darkest_and_the_brightest_world() {
        let middle = |look: &Look| to_linear(mean(look, 118) / 255.0) / to_linear(118.0 / 255.0);
        let dark = Look::new(&even(0.0, 0.25), 1.0, 0.6, [0.0, 0.0, 0.7]);
        assert!((0.58..0.68).contains(&middle(&dark)), "{}", middle(&dark));
        let bright = Look::new(&even(5.0, 2.5), 1.0, 0.6, [0.0, 0.0, 0.7]);
        assert!((1.2..1.6).contains(&middle(&bright)), "{}", middle(&bright));
        // White subtitles on black.
        for look in [&dark, &bright] {
            let (black, white) = (mean(look, 0), mean(look, 255));
            assert!(to_linear(black / 255.0) < 0.06, "{black}");
            assert!((to_linear(white / 255.0) + 0.05) / (to_linear(black / 255.0) + 0.05) > 4.5, "{black} {white}");
        }
    }

    #[test]
    fn a_picture_keeps_its_size_and_its_edges() {
        // One white column on black, at a width the nodes do not divide.
        let (w, h) = (333, 101);
        let mut rgba = [0, 0, 0, 255].repeat(w * h);
        for y in 0..h {
            rgba[(y * w + 170) * 4..][..3].fill(255);
        }
        let mut out = vec![7; 3];
        Look::new(&evening(), 1.0, 0.6, [0.0, 0.0, 0.7]).paint(&rgba, w, h, &mut out);
        assert_eq!(out.len(), rgba.len());
        for y in 0..h {
            let green = |x: usize| out[(y * w + x) * 4 + 1];
            assert!(green(170) > 150 && green(169) < 60 && green(171) < 60, "{y}: {} {} {}", green(169), green(170), green(171));
        }
        assert!(out.chunks_exact(4).all(|p| p[3] == 255));
    }
}
