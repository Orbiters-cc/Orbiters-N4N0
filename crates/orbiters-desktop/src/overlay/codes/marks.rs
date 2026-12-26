//! The QR codes marked in the view: which are kept, where, for how long, and how a mark looks. Places in, marks out, with no
//! SteamVR, so that it is tested without a headset.
//!
//! A mark is four corner ticks round the code and the host its link goes to under them, on a quiet capsule as "Stop
//! translating"'s ([`crate::overlay::floating::stop`]): no card round it. Its ticks stay outside the code's quiet border, so
//! that a marked code still reads (its next look keeps the mark).

use crate::overlay::floating::space::{self, Quad};
use egui::{pos2, vec2, Align2, Pos2, Rect, Stroke};
use orbiters_openvr::Matrix34;
use orbiters_translate::geometry::{self, EyeView, M34};
use orbiters_translate::place::Placed;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, widgets};

/// The most marks at once.
pub const MOST: usize = orbiters_qr::MOST_CODES;
/// A code looked at this long and this often without being read is gone (covered, taken down): its mark goes.
pub const UNREAD_FOR_S: f64 = 4.0;
pub const UNREAD_LOOKS: u32 = 4;
/// A mark not read again for this long goes, wherever the person looks meanwhile.
pub const KEPT_FOR_S: f64 = 20.0;
/// A second code with the same link, elsewhere, takes the mark over only once the first has gone unread this long.
const ELSEWHERE_AFTER_S: f64 = 3.0;
/// A code in view smaller than this (pixels of the eye's picture), or seen more slantwise than this (cosine), may well not be
/// read: a look that does not read it says nothing.
const READABLE_PX: f32 = 70.0;
const READABLE_FACING: f32 = 0.55;

/// A code's place: its middle, +X along it, +Y up it, +Z out of its face; and its side, metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub pose: M34,
    pub side: f32,
}

impl Spot {
    /// A code placed by the two eyes, turned by quarters so that its mark's words are upright for a head whose up is `up`:
    /// a code hung sideways or read upside down keeps its corners where they are.
    pub fn of(placed: &Placed, up: geometry::V3) -> Self {
        let (x, y, z) = (geometry::axis(&placed.pose, 0), geometry::axis(&placed.pose, 1), geometry::axis(&placed.pose, 2));
        let minus = |v: geometry::V3| geometry::scale(v, -1.0);
        let quarters = [(x, y), (minus(y), x), (minus(x), minus(y)), (y, minus(x))];
        let (x, y) = quarters.into_iter().max_by(|a, b| geometry::dot(a.1, up).total_cmp(&geometry::dot(b.1, up))).unwrap_or((x, y));
        Self { pose: geometry::from_axes(x, y, z, placed.centre()), side: (placed.width + placed.height) / 2.0 }
    }

    fn centre(&self) -> geometry::V3 {
        geometry::origin(&self.pose)
    }
}

/// One link read in a look; its place, when the eyes were asked for it this time.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    pub url: String,
    pub spot: Option<Spot>,
}

/// What one look saw: the left eye then (anchor space), the part of its picture that was read, and what was read in it.
#[derive(Clone, Debug)]
pub struct Look {
    pub view: EyeView,
    /// x, y, width, height, pixels of the whole eye.
    pub area: [u32; 4],
    pub read: Vec<Read>,
}

#[derive(Clone, Debug)]
pub struct Mark {
    pub id: u64,
    pub url: String,
    pub host: String,
    /// Where it is, in the world's anchor space ([`crate::overlay::world_motion::WorldMotion::anchor`]).
    pub spot: Spot,
    /// Seconds: when it was last read, and since when looks at it have not read it, how many.
    read_at: f64,
    unread: Option<(f64, u32)>,
}

#[derive(Default, Debug)]
pub struct Marks {
    marks: Vec<Mark>,
    next: u64,
}

impl Marks {
    pub fn all(&self) -> &[Mark] {
        &self.marks
    }

    pub fn get(&self, id: u64) -> Option<&Mark> {
        self.marks.iter().find(|m| m.id == id)
    }

    /// The world they were placed in is no longer followed: none of them is where it says.
    pub fn clear(&mut self) {
        self.marks.clear();
    }

    /// A look's findings, `now` seconds on.
    pub fn looked(&mut self, now: f64, look: &Look) {
        for read in &look.read {
            match self.marks.iter_mut().find(|m| m.url == read.url) {
                Some(mark) => {
                    if let Some(spot) = read.spot {
                        let distance = geometry::norm(geometry::sub(spot.centre(), geometry::origin(&look.view.eye)));
                        let apart = geometry::norm(geometry::sub(spot.centre(), mark.spot.centre()));
                        // The same link on another poster: the mark stays with the one it has while that one is still read.
                        if apart > mark.spot.side + 0.05 * distance && now - mark.read_at < ELSEWHERE_AFTER_S {
                            continue;
                        }
                        // Measured again nearly where it is: it does not tremble.
                        if apart > 0.02 * distance || (spot.side / mark.spot.side - 1.0).abs() > 0.1 {
                            mark.spot = spot;
                        }
                    }
                    mark.read_at = now;
                    mark.unread = None;
                }
                None => {
                    let Some(spot) = read.spot else { continue };
                    self.next += 1;
                    self.marks.push(Mark { id: self.next, host: host(&read.url), url: read.url.clone(), spot, read_at: now, unread: None });
                }
            }
        }
        for mark in &mut self.marks {
            if mark.read_at < now && readable(look, &mark.spot) {
                let (since, looks) = mark.unread.unwrap_or((now, 0));
                mark.unread = Some((since, looks + 1));
            }
        }
        // More than can show: those read last stay.
        self.marks.sort_by(|a, b| b.read_at.total_cmp(&a.read_at).then(a.id.cmp(&b.id)));
        self.marks.truncate(MOST);
        self.expire(now);
    }

    /// Lets go of those not read for too long.
    pub fn expire(&mut self, now: f64) {
        self.marks.retain(|m| now - m.read_at < KEPT_FOR_S && !m.unread.is_some_and(|(since, looks)| looks >= UNREAD_LOOKS && now - since >= UNREAD_FOR_S));
    }
}

/// The host a link opens, as the QR page's bar says it.
pub fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest).to_string()
}

/// Whether a look would have read a code at `spot`: whole in the part read, large enough, not too slantwise.
fn readable(look: &Look, spot: &Spot) -> bool {
    let half = spot.side / 2.0;
    let corners = [[-half, half], [half, half], [half, -half], [-half, -half]].map(|[x, y]| look.view.project(geometry::apply(&spot.pose, [x, y, 0.0])));
    let [Some(a), Some(b), Some(c), Some(d)] = corners else { return false };
    let [x, y, w, h] = look.area.map(|v| v as f32);
    let inside = [a, b, c, d].iter().all(|p| p[0] > x && p[0] < x + w && p[1] > y && p[1] < y + h);
    let across = (b[0] - a[0]).hypot(b[1] - a[1]).min((d[0] - a[0]).hypot(d[1] - a[1]));
    let to_eye = geometry::normalized(geometry::sub(geometry::origin(&look.view.eye), spot.centre()));
    inside && across > READABLE_PX && geometry::dot(geometry::axis(&spot.pose, 2), to_eye) > READABLE_FACING
}

/// A mark's picture, pixels.
pub const PX: [u32; 2] = [640, 720];
/// The ticks: how far outside the code (its quiet border is about this wide), their legs, their stroke; parts of the code's side.
const OUTSIDE: f32 = 0.16;
const LEG: f32 = 0.24;
const STROKE: f32 = 0.035;
/// From the ticks to the capsule, and the capsule's height at the least, parts of the side.
const GAP: f32 = 0.07;
const LEAST_TALL: f32 = 0.17;
/// The capsule's height as the eyes see it (radians): readable from anywhere, so against a far code it is large.
const TALL_SEEN: f32 = 1.9 * std::f32::consts::PI / 180.0;
/// Its height against the side goes by steps of this factor, so that a step nearer does not paint it again.
const STEP: f32 = 1.25;

/// The capsule's height, in parts of a code's side `side` metres seen from `distance`.
pub fn tall(side: f32, distance: f32) -> f32 {
    let wanted = (distance * TALL_SEEN / side.max(1e-3)).max(LEAST_TALL);
    (LEAST_TALL * STEP.powi(((wanted / LEAST_TALL).ln() / STEP.ln()).round() as i32)).min(1.4)
}

/// Where things are in a mark's picture, pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// The code itself, which the picture leaves clear.
    pub code: Rect,
    pub capsule: Rect,
}

/// A mark whose capsule is `tall` of the code's side and `long` times as wide as it is high.
pub fn layout(tall: f32, long: f32) -> Layout {
    let ticks = 1.0 + 2.0 * (OUTSIDE + STROKE);
    let (w, h) = (PX[0] as f32, PX[1] as f32);
    let side = (w / ticks.max(tall * long)).min(h / (ticks + GAP + tall)) * 0.98;
    let code = Rect::from_min_size(pos2((w - side) / 2.0, side * (OUTSIDE + STROKE) + 2.0), vec2(side, side));
    let top = code.bottom() + side * (OUTSIDE + STROKE + GAP);
    Layout { code, capsule: Rect::from_min_size(pos2((w - side * tall * long) / 2.0, top), vec2(side * tall * long, side * tall)) }
}

impl Layout {
    /// The picture's overlay for a code at `at`, `side` metres: its pose and its width.
    pub fn overlay(&self, at: &Matrix34, side: f32) -> (Matrix34, f32) {
        let k = side / self.code.width();
        let middle = pos2(PX[0] as f32 / 2.0, PX[1] as f32 / 2.0) - self.code.center();
        (space::offset(at, [middle.x * k, -middle.y * k, 0.0]), PX[0] as f32 * k)
    }

    /// What a laser points at: the ticks and the capsule, not the empty rest of the picture.
    pub fn target(&self, at: &Matrix34, side: f32) -> Quad {
        let k = side / self.code.width();
        let all = self.code.expand(self.code.width() * OUTSIDE).union(self.capsule);
        let off = all.center() - self.code.center();
        Quad { transform: space::offset(at, [off.x * k, -off.y * k, 0.0]), width: all.width() * k, height: all.height() * k }
    }
}

/// How the host is written: at most this many letters, a longer one losing its start (the end says whose it is).
const MOST_LETTERS: usize = 28;

pub fn shown_host(host: &str) -> String {
    let letters = host.chars().count();
    if letters <= MOST_LETTERS {
        return host.to_string();
    }
    format!("\u{2026}{}", host.chars().skip(letters - MOST_LETTERS + 1).collect::<String>())
}

/// How many times as wide as it is high the capsule of `host` is.
pub fn long(p: &egui::Painter, host: &str) -> f32 {
    const SIZE: f32 = 52.0;
    let wide = p.layout_job(Txt::new(shown_host(host), SIZE).weight(weight::SEMIBOLD).job(f32::INFINITY)).size().x;
    // As drawn in a capsule 100 high: a margin, the mark, the words, a margin.
    ((MARGIN * 2.0 + ICON + SPACE) * 100.0 + wide) / 100.0
}

const MARGIN: f32 = 0.42;
const ICON: f32 = 0.5;
const SPACE: f32 = 0.2;

/// The mark, a laser on it or not.
pub fn paint(p: &egui::Painter, at: &Layout, host: &str, pointed: bool) {
    let side = at.code.width();
    let ring = at.code.expand(side * (OUTSIDE + STROKE / 2.0));
    let stroke = side * STROKE * if pointed { 1.5 } else { 1.0 };
    let accent = theme::accent();
    // On a dark line a little wider, so that they show on any poster.
    for (wide, ink) in [(stroke * 1.9, theme::alpha(theme::ink_950(), 0.55)), (stroke, accent)] {
        for (corner, x, y) in [(ring.left_top(), 1.0, 1.0), (ring.right_top(), -1.0, 1.0), (ring.right_bottom(), -1.0, -1.0), (ring.left_bottom(), 1.0, -1.0)] {
            tick(p, corner, vec2(x, y) * side * LEG, wide, ink);
        }
    }
    let c = at.capsule;
    p.rect_filled(c, c.height() / 2.0, if pointed { accent } else { theme::alpha(theme::ink_950(), 0.82) });
    let ink = if pointed { theme::on_accent() } else { theme::fg() };
    let k = c.height();
    widgets::icon(p, pos2(c.left() + k * (MARGIN + ICON / 2.0), c.center().y), icons::ARROW_SQUARE_OUT, k * ICON, ink);
    let words = Txt::new(shown_host(host), k * 0.52).weight(weight::SEMIBOLD).color(ink);
    widgets::text_truncated(p, pos2(c.left() + k * (MARGIN + ICON + SPACE), c.center().y), Align2::LEFT_CENTER, &words, c.width() - k * (2.0 * MARGIN + ICON + SPACE) + 4.0);
}

fn tick(p: &egui::Painter, corner: Pos2, legs: egui::Vec2, wide: f32, ink: egui::Color32) {
    p.add(egui::Shape::line(vec![corner + vec2(legs.x, 0.0), corner, corner + vec2(0.0, legs.y)], Stroke::new(wide, ink)));
}

#[cfg(test)]
mod tests;
