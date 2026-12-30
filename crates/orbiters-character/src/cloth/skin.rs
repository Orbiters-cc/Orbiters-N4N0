//! What a cloth lies on: the avatar's own surface as seen from outside, whatever its meshes are made of (layers, cards of fur, open
//! ends), as some thousand places with the way out of it at each and what bones carry them. Found once when the avatar is read; in a
//! frame only those near the cloth are worked out ([`Posed`]).
use crate::mesh::Model;
use crate::rig::Rig;
use crate::skeleton::Skeleton;
use glam::{Affine3A, Mat4, Vec3, Vec3A};
use std::sync::Arc;

/// How far apart the places are, hip heights.
pub(super) const APART: f32 = 0.017;
/// Trunk, neck and shoulders; the arms without the hands; the head with its hair. A cloth can lie between two of them.
pub(super) const KINDS: usize = 3;
pub(super) const BODY: usize = 0;
const ARMS: usize = 1;
pub(super) const HEAD: usize = 2;
/// And how far apart the few of them are from which one looks for the nearest.
pub(super) const FEW: f32 = APART * 4.5;
const NEAR: usize = 8;

#[derive(Clone, Copy, Debug)]
struct Place {
    /// Hip heights, as the avatar stands in its scene.
    at: Vec3A,
    out: Vec3A,
    joints: [u16; 4],
    weights: [f32; 4],
    /// Those around it, of its own kind; itself where there are fewer.
    near: [u16; NEAR],
}

/// The avatar's outside, above its hips.
pub struct Skin {
    places: Vec<Place>,
    /// Some of each kind, spread over all of it.
    few: [Vec<u16>; KINDS],
    /// Which bones, and what takes a place into each one's space.
    binds: Vec<(usize, Mat4)>,
}

struct Dot {
    at: Vec3A,
    out: Vec3A,
    corner: u32,
}
struct Grid {
    from: Vec3A,
    n: [usize; 3],
}
impl Grid {
    fn index(&self, c: [usize; 3]) -> usize {
        (c[2] * self.n[1] + c[1]) * self.n[0] + c[0]
    }
    fn cell(&self, p: Vec3A) -> Option<[usize; 3]> {
        let c = (p - self.from) / APART;
        let ok = c.cmpge(Vec3A::ZERO).all() && (0..3).all(|k| (c[k] as usize) < self.n[k]);
        ok.then(|| [c.x as usize, c.y as usize, c.z as usize])
    }
    fn len(&self) -> usize {
        self.n.iter().product()
    }
}

impl Skin {
    pub fn len(&self) -> usize {
        self.places.len()
    }
    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// None where nothing of it could be found. Some hundredths of a second.
    pub fn new(model: &Model, rig: &Rig, s: &Skeleton) -> Option<Arc<Self>> {
        let u = rig.unit;
        // Which kind each of the meshes' joints is of; None: not a thing to lie on.
        let arms = rig.arm_bones();
        let joints = rig.joints();
        let legs = [0, 1].map(|k| joints[crate::wear::body::leg(k)]);
        let kind = |b: usize| {
            let mut at = Some(b);
            while let Some(i) = at {
                if arms.iter().any(|a| a[3] == Some(i)) || legs.contains(&Some(i)) || rig.tails.iter().any(|t| t.first() == Some(&i)) {
                    return None;
                }
                if arms.iter().any(|a| a[1] == Some(i)) {
                    return Some(ARMS);
                }
                if i == rig.head_bone() {
                    return Some(HEAD);
                }
                if i == rig.hips {
                    return Some(BODY);
                }
                at = s.parent(i);
            }
            None
        };
        let kinds: Vec<Option<usize>> = model.binds.iter().map(|(b, _)| kind(*b)).collect();
        let of = |v: u32| {
            let v = &model.vertices[v as usize];
            let k = (0..4).max_by_key(|k| v.weights[*k]).unwrap_or(0);
            kinds.get(usize::from(v.joints[k])).copied().flatten()
        };

        // The room it is looked at in.
        let (mut a, mut b) = (Vec3A::MAX, Vec3A::MIN);
        for (i, v) in model.vertices.iter().enumerate() {
            if of(i as u32).is_some() {
                let p = Vec3A::from(v.pos) / u;
                (a, b) = (a.min(p), b.max(p));
            }
        }
        if a.x > b.x {
            return None;
        }
        let pad = Vec3A::splat(APART * 3.0);
        (a, b) = (a.max(Vec3A::new(-1.0, 0.85, -0.6)) - pad, b.min(Vec3A::new(1.0, 2.6, 0.6)) + pad);
        let n = ((b - a) / APART).ceil().max(Vec3A::ONE);
        let grid = Grid { from: a, n: [n.x as usize, n.y as usize, n.z as usize] };

        // Dots all over its triangles.
        let mut dots: Vec<Dot> = vec![];
        for t in model.indices.chunks_exact(3) {
            let v = [t[0], t[1], t[2]].map(|i| &model.vertices[i as usize]);
            let [p, q, r] = v.map(|v| Vec3A::from(v.pos) / u);
            let (low, high) = (p.min(q).min(r), p.max(q).max(r));
            if high.cmplt(a).any() || low.cmpgt(b).any() {
                continue;
            }
            let [x, y, z] = v.map(|v| Vec3A::new(v.normal[0].into(), v.normal[1].into(), v.normal[2].into()));
            let long = p.distance(q).max(q.distance(r)).max(r.distance(p));
            let m = ((long / (APART * 0.5)).ceil() as usize).clamp(1, 200);
            for i in 0..m {
                for j in 0..m - i {
                    let (e, f) = ((i as f32 + 0.33) / m as f32, (j as f32 + 0.33) / m as f32);
                    let g = 1.0 - e - f;
                    let at = p * e + q * f + r * g;
                    if grid.cell(at).is_some() {
                        let corner = if e >= f && e >= g { t[0] } else if f >= g { t[1] } else { t[2] };
                        dots.push(Dot { at, out: (x * e + y * f + z * g).normalize_or_zero(), corner });
                    }
                }
            }
        }
        if dots.is_empty() {
            return None;
        }
        // By cells.
        let cell = |d: &Dot| grid.cell(d.at).map_or(0, |c| grid.index(c));
        let mut first = vec![0u32; grid.len() + 1];
        dots.iter().for_each(|d| first[cell(d) + 1] += 1);
        (1..first.len()).for_each(|i| first[i] += first[i - 1]);
        let mut next = first.clone();
        let mut order = vec![0u32; dots.len()];
        for (i, d) in dots.iter().enumerate() {
            let c = cell(d);
            order[next[c] as usize] = i as u32;
            next[c] += 1;
        }
        drop(next);

        // What can be reached from outside without going through it.
        let mut solid = vec![1.0f32; grid.len()];
        let empty = |i: usize| first[i] == first[i + 1];
        let mut stack: Vec<[usize; 3]> = vec![];
        for z in 0..grid.n[2] {
            for y in 0..grid.n[1] {
                for x in 0..grid.n[0] {
                    let c = [x, y, z];
                    // (Not from below: there the body is cut off and open.)
                    let edge = c[1] + 1 == grid.n[1] || [0, 2].iter().any(|k| c[*k] == 0 || c[*k] + 1 == grid.n[*k]);
                    if edge && empty(grid.index(c)) {
                        solid[grid.index(c)] = 0.0;
                        stack.push(c);
                    }
                }
            }
        }
        while let Some(c) = stack.pop() {
            for k in 0..3 {
                for d in [-1isize, 1] {
                    let Some(v) = c[k].checked_add_signed(d).filter(|v| *v < grid.n[k]) else { continue };
                    let mut c = c;
                    c[k] = v;
                    let i = grid.index(c);
                    if solid[i] > 0.0 && empty(i) {
                        solid[i] = 0.0;
                        stack.push(c);
                    }
                }
            }
        }
        // The way out: down the slope of that, blurred.
        let step = [1, grid.n[0], grid.n[0] * grid.n[1]];
        let mut blurred = solid.clone();
        for _ in 0..2 {
            for s in step {
                let from = blurred.clone();
                for i in s..from.len() - s {
                    blurred[i] = (from[i - s] + from[i] * 2.0 + from[i + s]) * 0.25;
                }
            }
        }

        // A place wherever the outside begins, moved onto the outermost of what is there.
        let mut places: Vec<(Place, usize)> = vec![];
        let mut at_cell = vec![u32::MAX; grid.len()];
        let mut around: Vec<(f32, f32, u32)> = vec![];
        for z in 1..grid.n[2] - 2 {
            for y in 1..grid.n[1] - 2 {
                for x in 1..grid.n[0] - 2 {
                    let i = grid.index([x, y, z]);
                    let corners: [usize; 8] = std::array::from_fn(|k| i + (k & 1) + (k >> 1 & 1) * step[1] + (k >> 2) * step[2]);
                    let full = corners.iter().filter(|c| solid[**c] > 0.0).count();
                    if full == 0 || full == 8 {
                        continue;
                    }
                    let slope = |bit: usize| (0..8).map(|k| if k & bit > 0 { -blurred[corners[k]] } else { blurred[corners[k]] }).sum::<f32>();
                    let out = Vec3A::new(slope(1), slope(2), slope(4)).normalize_or_zero();
                    let from = grid.from + Vec3A::new(x as f32 + 1.0, y as f32 + 1.0, z as f32 + 1.0) * APART;
                    around.clear();
                    for dz in 0..4 {
                        for dy in 0..4 {
                            let c = grid.index([x - 1, y - 1 + dy, z - 1 + dz]);
                            for o in &order[first[c] as usize..first[c + 4] as usize] {
                                let d = &dots[*o as usize];
                                let to = d.at - from;
                                let high = to.dot(out);
                                let side = (to.length_squared() - high * high) / (APART * APART * 0.81);
                                if side < 1.0 && d.out.dot(out) > 0.15 {
                                    around.push((high, 1.0 - side, *o));
                                }
                            }
                        }
                    }
                    // (Nothing that looks this way: the inside of an open end.)
                    let Some(top) = around.iter().map(|a| a.0).max_by(f32::total_cmp) else { continue };
                    let (mut all, mut high, mut way, mut best) = (0.0, 0.0, Vec3A::ZERO, (0.0, 0));
                    for (h, near, o) in &around {
                        let w = near * ((h - top) / (APART * 0.22)).exp();
                        (all, high) = (all + w, high + h * w);
                        way += dots[*o as usize].out * w;
                        if w > best.0 {
                            best = (w, *o);
                        }
                    }
                    let at = from + out * (high / all);
                    let corner = dots[best.1 as usize].corner;
                    let Some(kind) = of(corner) else { continue };
                    let Some(c) = grid.cell(at) else { continue };
                    // On its way out it comes to the back of the body's own surface: this is the inside of it, got into by some opening.
                    let within = (3..60).find_map(|k| {
                        let c = grid.index(grid.cell(at + out * (APART * 0.8 * k as f32))?);
                        let (mut back, mut n) = (0.0, 0);
                        for o in &order[first[c] as usize..first[c + 1] as usize] {
                            let d = &dots[*o as usize];
                            if of(d.corner) == Some(BODY) {
                                (back, n) = (back + d.out.dot(out), n + 1);
                            }
                        }
                        (n > 0).then(|| back > 0.2 * n as f32)
                    });
                    if kind == BODY && within == Some(true) {
                        continue;
                    }
                    let twin = (0..27).any(|k| {
                        let c = [c[0] + k % 3, c[1] + k / 3 % 3, c[2] + k / 9];
                        (0..3).all(|k| c[k] > 0 && c[k] <= grid.n[k]) && {
                            let q = at_cell[grid.index(c.map(|v| v - 1))];
                            q != u32::MAX && places[q as usize].0.at.distance_squared(at) < (0.5 * APART) * (0.5 * APART)
                        }
                    });
                    if twin || at_cell[grid.index(c)] != u32::MAX {
                        continue;
                    }
                    let v = &model.vertices[corner as usize];
                    at_cell[grid.index(c)] = places.len() as u32;
                    places.push((
                        Place {
                            at,
                            out: (out + (way / all).normalize_or_zero()).normalize_or(out),
                            joints: v.joints,
                            weights: v.weights.map(|w| f32::from(w) / 65535.0),
                            near: [0; NEAR],
                        },
                        kind,
                    ));
                }
            }
        }
        if places.len() > usize::from(u16::MAX) {
            return None;
        }
        // Who is beside whom: the nearest in each of eight directions. What has hardly anybody round it is a whisker or a hair.
        for last in [false, true] {
            let mut alone = vec![false; places.len()];
            for i in 0..places.len() {
                let (p, kind) = places[i];
                let x = p.out.any_orthonormal_vector();
                let y = p.out.cross(x);
                let mut best = [(f32::MAX, i as u16); NEAR];
                let Some(c) = grid.cell(p.at) else { continue };
                for dz in -2isize..=2 {
                    for dy in -2isize..=2 {
                        for dx in -2isize..=2 {
                            let Some(c) = [(0, dx), (1, dy), (2, dz)].iter().try_fold([0; 3], |mut o, (k, d)| {
                                o[*k] = c[*k].checked_add_signed(*d).filter(|v| *v < grid.n[*k])?;
                                Some(o)
                            }) else {
                                continue;
                            };
                            let k = at_cell[grid.index(c)] as usize;
                            if k == i || k >= places.len() || places[k].1 != kind || places[k].0.out.dot(p.out) < -0.2 {
                                continue;
                            }
                            let to = places[k].0.at - p.at;
                            let way = ((to.dot(y).atan2(to.dot(x)) / std::f32::consts::TAU + 1.0) * NEAR as f32) as usize % NEAR;
                            let far = to.length();
                            if far < best[way].0 && far < APART * 2.4 {
                                best[way] = (far, k as u16);
                            }
                        }
                    }
                }
                places[i].0.near = best.map(|b| b.1);
                alone[i] = best.iter().filter(|b| b.0 < f32::MAX).count() < 5;
            }
            if last {
                break;
            }
            let mut to = 0;
            let mut number = vec![u32::MAX; places.len()];
            for i in 0..places.len() {
                if !alone[i] {
                    places[to] = places[i];
                    number[i] = to as u32;
                    to += 1;
                }
            }
            places.truncate(to);
            at_cell.iter_mut().filter(|c| **c != u32::MAX).for_each(|c| *c = number[*c as usize]);
        }
        // What stands out by a little is taken back a little.
        let flat: Vec<Vec3A> = places
            .iter()
            .map(|(p, _)| {
                let (mut high, mut n) = (0.0, 0.0);
                for q in p.near {
                    high += (places[usize::from(q)].0.at - p.at).dot(p.out);
                    n += 1.0;
                }
                p.at + p.out * (high / n * 0.35).clamp(-APART * 0.35, APART * 0.2)
            })
            .collect();
        places.iter_mut().zip(flat).for_each(|(p, at)| p.0.at = at);

        let mut few: [Vec<u16>; KINDS] = Default::default();
        for (i, (p, kind)) in places.iter().enumerate() {
            if few[*kind].iter().all(|f| places[usize::from(*f)].0.at.distance_squared(p.at) > FEW * FEW) {
                few[*kind].push(i as u16);
            }
        }
        // Only the bones that carry some of it.
        // (Largest first, and none that hardly count.)
        let mut binds = vec![];
        let mut number = vec![u16::MAX; model.binds.len()];
        let mut places: Vec<Place> = places.into_iter().map(|p| p.0).collect();
        for p in &mut places {
            let mut by: [(f32, u16); 4] = std::array::from_fn(|k| (if p.weights[k] < 0.04 { 0.0 } else { p.weights[k] }, p.joints[k]));
            by.sort_by(|a, b| b.0.total_cmp(&a.0));
            let all = by.iter().map(|b| b.0).sum::<f32>().max(1e-6);
            (p.weights, p.joints) = (by.map(|b| b.0 / all), by.map(|b| b.1));
            for k in 0..4 {
                if p.weights[k] <= 0.0 {
                    p.joints[k] = 0;
                    continue;
                }
                let j = usize::from(p.joints[k]);
                if number[j] == u16::MAX {
                    number[j] = binds.len() as u16;
                    // From and to hip heights.
                    let (b, m) = model.binds[j];
                    binds.push((b, m * Mat4::from_scale(Vec3::splat(u))));
                }
                p.joints[k] = number[j];
            }
        }
        (!few[BODY].is_empty()).then(|| Arc::new(Self { places, few, binds }))
    }

    /// Every bone's way from the places to the stage, hip heights.
    fn palette(&self, s: &Skeleton, unit: f32, out: &mut Vec<Affine3A>) {
        out.clear();
        let to = Mat4::from_scale(Vec3::splat(1.0 / unit));
        out.extend(self.binds.iter().map(|(b, m)| Affine3A::from_mat4(to * s.world[*b] * *m)));
    }
}

/// Where a cloth's point touches the surface: which way is out there, how far out it is, and how the surface goes there.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Touching {
    pub out: Vec3A,
    /// `out` times a place on it.
    pub level: f32,
    /// How far that place has come since the last pose.
    pub went: Vec3A,
    /// How far beyond an edge of it.
    pub beyond: f32,
    pub there: bool,
}

/// The surface in the poses of two moments, as much of it as is asked for.
#[derive(Clone)]
pub(super) struct Posed {
    pub skin: Arc<Skin>,
    last: Vec<Affine3A>,
    now: Vec<Affine3A>,
    /// Between the two, for a long frame in several parts.
    from: Vec<Affine3A>,
    to: Vec<Affine3A>,
    at: Vec<Vec3A>,
    out: Vec<Vec3A>,
    done: Vec<u32>,
    turn: u32,
}
impl Posed {
    pub fn new(skin: Arc<Skin>) -> Self {
        let n = skin.len();
        let z = vec![Vec3A::ZERO; n];
        Self { skin, last: vec![], now: vec![], from: vec![], to: vec![], at: z.clone(), out: z, done: vec![0; n], turn: 1 }
    }
    /// The body is posed so now.
    pub fn pose(&mut self, s: &Skeleton, unit: f32) {
        std::mem::swap(&mut self.last, &mut self.now);
        self.skin.palette(s, unit, &mut self.now);
        if self.last.len() != self.now.len() {
            self.last.clone_from(&self.now);
        }
    }
    /// It was so all along.
    pub fn stay(&mut self) {
        self.last.clone_from(&self.now);
        self.turn += 2;
    }
    /// The stage's origin has moved.
    pub fn carry(&mut self, by: Vec3A) {
        self.now.iter_mut().chain(&mut self.last).for_each(|m| m.translation += by);
        self.turn += 2;
    }
    /// From `a` to `b` of the way between the last pose and this one.
    pub fn between(&mut self, a: f32, b: f32) {
        let mix = |out: &mut Vec<Affine3A>, x: f32, (l, n): (&[Affine3A], &[Affine3A])| {
            out.clear();
            if x <= 0.0 {
                out.extend_from_slice(l);
            } else if x >= 1.0 {
                out.extend_from_slice(n);
            } else {
                out.extend(l.iter().zip(n).map(|(l, n)| Affine3A { matrix3: l.matrix3 + (n.matrix3 - l.matrix3) * x, translation: l.translation.lerp(n.translation, x) }));
            }
        };
        mix(&mut self.from, a, (&self.last, &self.now));
        mix(&mut self.to, b, (&self.last, &self.now));
        self.turn += 1;
    }

    #[inline]
    fn see(&mut self, i: usize) -> Vec3A {
        if self.done[i] != self.turn {
            let p = &self.skin.places[i];
            let mut m = self.to[usize::from(p.joints[0])];
            if p.weights[1] > 0.0 {
                m.matrix3 *= p.weights[0];
                m.translation *= p.weights[0];
                for (j, w) in p.joints.iter().zip(p.weights).skip(1) {
                    if w <= 0.0 {
                        break;
                    }
                    let o = &self.to[usize::from(*j)];
                    m.matrix3 += o.matrix3 * w;
                    m.translation += o.translation * w;
                }
            }
            (self.at[i], self.out[i]) = (m.transform_point3a(p.at), m.transform_vector3a(p.out));
            self.done[i] = self.turn;
        }
        self.at[i]
    }

    /// The very nearest of a kind, by looking at all of them.
    pub fn nearest(&mut self, kind: usize, x: Vec3A) -> Option<(Vec3A, Vec3A, f32)> {
        let few = self.skin.few[kind].clone();
        let i = few.into_iter().map(|i| self.walk(i, x)).min_by(|a, b| a.1.total_cmp(&b.1))?;
        Some((self.at[usize::from(i.0)], self.out[usize::from(i.0)].normalize_or_zero(), i.1.sqrt()))
    }

    /// The nearest of the few of a kind.
    pub fn look(&mut self, kind: usize, x: Vec3A) -> Option<(u16, f32)> {
        let skin = self.skin.clone();
        let mut best: Option<(u16, f32)> = None;
        for &i in &skin.few[kind] {
            let d = self.see(usize::from(i)).distance_squared(x);
            if best.is_none_or(|b| d < b.1) {
                best = Some((i, d));
            }
        }
        best
    }

    /// From one that was near to the one that is nearest now. Answers how far that is, squared.
    pub fn walk(&mut self, mut i: u16, x: Vec3A) -> (u16, f32) {
        let mut d = self.see(usize::from(i)).distance_squared(x);
        for _ in 0..24 {
            let from = i;
            for k in self.skin.places[usize::from(from)].near {
                let e = self.see(usize::from(k)).distance_squared(x);
                if e < d {
                    (i, d) = (k, e);
                }
            }
            if i == from {
                break;
            }
        }
        (i, d)
    }
    pub fn place(&mut self, i: u16) -> Vec3A {
        self.see(usize::from(i))
    }
    /// How far a place has come.
    pub fn went(&mut self, i: u16) -> Vec3A {
        let p = &self.skin.places[usize::from(i)];
        let mut was = Vec3A::ZERO;
        for (j, w) in p.joints.iter().zip(p.weights) {
            if w <= 0.0 {
                break;
            }
            was += self.from[usize::from(*j)].transform_point3a(p.at) * w;
        }
        self.see(usize::from(i)) - was
    }

    /// The surface round place `i`, which is the nearest to `x`, `d` (squared) away.
    pub fn touching(&mut self, i: u16, x: Vec3A, d: f32) -> Touching {
        let went = self.went(i);
        const R: f32 = 1.0 / (1.7 * APART * 1.7 * APART);
        let own = usize::from(i);
        let (mut all, mut high, mut out) = (1.0, (x - self.at[own]).dot(self.out[own]), self.out[own]);
        for k in self.skin.places[own].near {
            if k == i {
                continue;
            }
            let p = self.see(usize::from(k));
            let to = x - p;
            let w = (1.0 - (to.length_squared() - d) * R).max(0.0);
            let w = w * w;
            let n = self.out[usize::from(k)];
            all += w;
            high += to.dot(n) * w;
            out += n * w;
        }
        // (The ways out are as long as the bones make them.)
        let long = out.length().max(1e-9);
        let own_long = self.out[own].length().max(1e-9);
        let high = high / (all * own_long);
        let out = out / long;
        // Beyond an edge of it (where another kind goes on, or nothing) it curves away.
        let beyond = ((d - high * high).max(0.0).sqrt() - APART * 0.8).max(0.0);
        Touching {
            out,
            level: out.dot(x) - high - beyond * beyond / (0.5 * APART),
            went,
            beyond,
            there: beyond < 1.2 * APART,
        }
    }
}
