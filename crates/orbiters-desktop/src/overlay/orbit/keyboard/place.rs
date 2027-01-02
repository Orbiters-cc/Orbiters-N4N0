//! Where the headset's keyboard stands: under the page it types in as the eyes see it, nearer than it, leaning to the face as a desk's keyboard
//! does, and clear of the page and of the rest of the menus. It stays put in the room while it is typed on; when the menu has gone elsewhere it
//! comes after it. It is there for menus that stand in the room: on the hand that holds them it would hang out of reach (the owner), and the keys
//! are the page's.
//!
//! "Under as the eyes see it" is a plane through the eyes with the page over it and the keyboard below: neither then hides the other, and they
//! cannot meet. Only a menu put so low that this would have the keys at the person's feet has them lie over its foot instead, before it.

use super::SIZE;
use crate::overlay::floating::space::{self, Quad, V3};
use orbiters_openvr::Matrix34;

/// How far from the eyes it is, and at the nearest when something is in the way.
const FAR_M: f32 = 0.70;
const NEAR_M: f32 = 0.40;
/// How wide it is, that far; nearer, it is smaller by as much, so its keys look as large (5.5 degrees across).
const WIDE_M: f32 = 0.78;
/// How much nearer than the page it is, along the floor.
const BEFORE_PAGE_M: f32 = 0.05;
/// How much flatter it lies than straight to the face.
const LEAN: f32 = 8.0;
/// Seen between it and what is over it.
const GAP: f32 = 3.0;
/// How low its middle may be to clear the whole menu's foot, and at all.
const LOW: f32 = 56.0;
const LOWEST: f32 = 68.0;
/// The least of its size it is, under a page put so low that there is no more room for it.
const LEAST: f32 = 0.78;
/// Its middle is never higher than this, over a page put high.
const HIGHEST: f32 = 24.0;
/// What is left between it and anything else.
const CLEAR_M: f32 = 0.025;

/// What it stands among, this turn.
pub struct Scene<'a> {
    pub head: Matrix34,
    /// The page and its head: to be read over it. The first is what it stands before.
    pub page: &'a [Quad],
    /// VRChat's wheel or its camera, and the rest of ours.
    pub menus: &'a [Quad],
    /// The menus' size (Settings).
    pub size: f32,
}

/// The level way to what it stands before, and to the right of it.
fn ways(scene: &Scene) -> (V3, V3) {
    let eyes = space::position(&scene.head);
    let level = |v: V3| space::unit([v[0], 0.0, v[2]]);
    let to = scene.page.first().map(|q| space::sub(space::position(&q.transform), eyes)).filter(|v| v[0].hypot(v[2]) > 0.08);
    let ahead = to.and_then(level).or_else(|| level(space::scale(space::axis(&scene.head, 2), -1.0))).unwrap_or([0.0, 0.0, -1.0]);
    (ahead, [-ahead[2], 0.0, ahead[0]])
}

fn corners(q: &Quad) -> [V3; 4] {
    [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].map(|uv| q.point(0.0, uv))
}

/// How far under the eyes' level the lowest of `quads` is, in degrees, looking along `ahead`: the plane through the eyes, level across that way, that
/// has them all over it.
fn foot(quads: &[Quad], eyes: V3, ahead: V3) -> Option<f32> {
    quads.iter().filter(|q| q.width > 0.0).flat_map(corners).map(|c| {
        let v = space::sub(c, eyes);
        (-v[1]).atan2(space::dot(v, ahead).max(0.05)).to_degrees()
    }).reduce(f32::max)
}

/// The keyboard with its middle `far` from the eyes, `under` degrees below their level.
fn standing(eyes: V3, (ahead, right): (V3, V3), far: f32, under: f32, size: f32) -> Quad {
    let (sin, cos) = under.to_radians().sin_cos();
    let look = space::add(space::scale(ahead, cos), [0.0, -sin, 0.0]);
    // Its own up: the face's, leaned back by as much as it lies flatter.
    let (lean_sin, lean_cos) = LEAN.to_radians().sin_cos();
    let face_up = space::add(space::scale(ahead, sin), [0.0, cos, 0.0]);
    let up = space::add(space::scale(face_up, lean_cos), space::scale(look, lean_sin));
    let width = WIDE_M * size * far / FAR_M;
    Quad { transform: space::from_axes(right, up, space::cross(right, up), space::add(eyes, space::scale(look, far))), width, height: width * SIZE[1] / SIZE[0] }
}

/// From its middle up to its top edge, as the eyes see it, in degrees.
fn half(size: f32) -> f32 {
    let half = WIDE_M * size / FAR_M * SIZE[1] / SIZE[0] / 2.0;
    let (sin, cos) = LEAN.to_radians().sin_cos();
    (half * cos).atan2(1.0 + half * sin).to_degrees()
}

/// Where `a` to `b` goes through `q`.
fn pierces(q: &Quad, a: V3, b: V3) -> bool {
    let way = space::sub(b, a);
    q.hit(a, way, 0.0).is_some_and(|h| h.distance <= 1.0)
}

/// How far apart two are; 0 when they meet.
fn apart(a: &Quad, b: &Quad) -> f32 {
    const STEPS: usize = 8;
    // Far from each other, how far does not matter.
    let round = |q: &Quad| q.width.hypot(q.height) / 2.0;
    let least = space::length(space::sub(space::position(&a.transform), space::position(&b.transform))) - round(a) - round(b);
    if least > 0.1 {
        return least;
    }
    let one = |a: &Quad, b: &Quad| {
        let c = corners(a);
        (0..4).map(|i| {
            let (from, to) = (c[i], c[(i + 1) % 4]);
            if pierces(b, from, to) {
                return 0.0;
            }
            (0..STEPS).map(|s| b.nearest(space::add(from, space::scale(space::sub(to, from), s as f32 / STEPS as f32))).1).fold(f32::MAX, f32::min)
        }).fold(f32::MAX, f32::min)
    };
    one(a, b).min(one(b, a))
}

/// How much is left round it beyond what must be: under 0, it is in something.
pub fn room(at: &Quad, scene: &Scene) -> f32 {
    scene.page.iter().chain(scene.menus).filter(|q| q.width > 0.0).map(|q| apart(at, q) - CLEAR_M).fold(f32::MAX, f32::min)
}

/// How much of the page it hides, in degrees up from the page's foot.
pub fn hides(at: &Quad, scene: &Scene) -> f32 {
    let eyes = space::position(&scene.head);
    let right = space::axis(&at.transform, 0);
    let ahead = [right[2], 0.0, -right[0]];
    let top = space::sub(at.point(0.0, [0.5, 0.0]), eyes);
    let top = (-top[1]).atan2(space::dot(top, ahead).max(0.05)).to_degrees();
    foot(scene.page, eyes, ahead).map_or(0.0, |foot| (foot - top).max(0.0))
}

/// Where it belongs now.
pub fn place(scene: &Scene) -> Quad {
    let eyes = space::position(&scene.head);
    let size = scene.size.clamp(0.8, 1.25);
    let way = ways(scene);
    let below = |quads: &[Quad], size: f32| foot(quads, eyes, way.0).map_or(HIGHEST, |f| f + GAP + half(size));
    let all = below(scene.page, size).max(below(scene.menus, size));
    // Put low: under the page alone, and smaller by what is missing.
    let over = below(scene.page, size) - LOWEST;
    let size = if over > 0.0 { (size * (1.0 - over / half(size))).max(LEAST).min(size) } else { size };
    let under = if all <= LOW { all } else { below(scene.page, size).min(LOWEST) }.max(HIGHEST);
    let before = scene.page.first().map_or(FAR_M, |q| space::dot(space::sub(space::position(&q.transform), eyes), way.0) - BEFORE_PAGE_M);
    let most = FAR_M.min(before / under.to_radians().cos()).max(NEAR_M);
    // As far as it may be; nearer where that is in something, and the least in it when nowhere is clear.
    let mut best: Option<(f32, Quad)> = None;
    for step in 0..=6 {
        let at = standing(eyes, way, most + (NEAR_M - most) * step as f32 / 6.0, under, size);
        let room = room(&at, scene);
        if room >= 0.0 {
            return at;
        }
        if best.as_ref().is_none_or(|(b, _)| room > *b) {
            best = Some((room, at));
        }
    }
    best.map_or_else(|| standing(eyes, way, FAR_M, 40.0, size), |(_, at)| at)
}

/// How far the menu must have gone for the keyboard to come after it, and how long it must have been still; so far, at once.
const LEFT_M: f32 = 0.06;
const LEFT_DEGREES: f32 = 12.0;
const STILL_S: f32 = 0.25;
const STILL_M: f32 = 0.02;
const FAR_LEFT_M: f32 = 0.35;
/// How much of the page it may come to hide before it moves even while it is typed on.
const HIDES: f32 = 4.0;
/// It goes there in about three of these.
const GOES_S: f32 = 0.07;
/// How often it looks whether it is still where it belongs, while nothing carries the menu.
const LOOKS_S: f32 = 0.05;

/// The keyboard as it stands in the room.
#[derive(Clone, Copy, Debug)]
pub struct Stand {
    pub at: Quad,
    goal: Quad,
    page: V3,
    still: f32,
    looked: f32,
}

/// What happens round it this turn.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    /// A laser is on its keys, or a trigger held on one: it holds still.
    pub typed_on: bool,
    /// A hand carries the menu: it goes along.
    pub carried: bool,
    /// Reduce motion: it is there at once.
    pub at_once: bool,
}

fn towards(a: &Quad, b: &Quad, by: f32) -> Quad {
    let mix = |a: V3, b: V3| space::add(space::scale(a, 1.0 - by), space::scale(b, by));
    let axis = |i: usize| mix(space::axis(&a.transform, i), space::axis(&b.transform, i));
    let Some((z, x)) = space::unit(axis(2)).and_then(|z| Some((z, space::unit(space::cross(axis(1), z))?))) else { return *b };
    Quad {
        transform: space::from_axes(x, space::cross(z, x), z, mix(space::position(&a.transform), space::position(&b.transform))),
        width: a.width + (b.width - a.width) * by,
        height: a.height + (b.height - a.height) * by,
    }
}

impl Stand {
    pub fn new(scene: &Scene) -> Self {
        let at = place(scene);
        Self { at, goal: at, page: Self::page(scene), still: 0.0, looked: 0.0 }
    }

    /// Carried `by` as much as the person's room was: nothing of the menu went anywhere.
    pub fn carry(&mut self, by: &Matrix34) {
        self.at.transform = space::compose(by, &self.at.transform);
        self.goal.transform = space::compose(by, &self.goal.transform);
        self.page = space::apply(by, self.page);
    }

    fn page(scene: &Scene) -> V3 {
        scene.page.first().map_or([0.0; 3], |q| space::position(&q.transform))
    }

    pub fn turn(&mut self, scene: &Scene, now: Now, dt: f32) -> Quad {
        let page = Self::page(scene);
        if space::length(space::sub(page, self.page)) > STILL_M {
            (self.page, self.still) = (page, 0.0);
        } else {
            self.still += dt;
        }
        self.looked += dt;
        if now.carried || self.looked >= LOOKS_S {
            self.looked = 0.0;
            let want = place(scene);
            let left = space::length(space::sub(space::position(&want.transform), space::position(&self.goal.transform)));
            let turned = |i: usize| space::dot(space::axis(&want.transform, i), space::axis(&self.goal.transform, i)).clamp(-1.0, 1.0).acos().to_degrees();
            let gone = left > LEFT_M || turned(0).max(turned(2)) > LEFT_DEGREES;
            // In the way as it stands, and less so where it would go: it cannot wait.
            let (stuck, hides_now) = (room(&self.goal, scene), hides(&self.goal, scene));
            let must = stuck < -0.01 && room(&want, scene) > stuck + 0.005 || hides_now > HIDES && hides(&want, scene) < hides_now - 2.0;
            if must || now.carried || !now.typed_on && (gone && self.still >= STILL_S || left > FAR_LEFT_M) {
                self.goal = want;
            }
        }
        self.at = if now.at_once { self.goal } else { towards(&self.at, &self.goal, 1.0 - (-dt.max(0.0) / GOES_S).exp()) };
        // On its way through something: it is there.
        if room(&self.at, scene) < -0.01 && room(&self.goal, scene) > room(&self.at, scene) {
            self.at = self.goal;
        }
        self.at
    }
}

#[cfg(test)]
mod tests;
