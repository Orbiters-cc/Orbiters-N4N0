//! The map: 20 cm voxels around the player, each free, solid or unknown.

use crate::{along, dot, length, sub, V};
use std::collections::VecDeque;

/// Side of a voxel, metres.
pub const VOXEL: f32 = 0.2;
/// How far the map reaches around the player: sideways, below and above, metres.
const AROUND_M: f32 = 20.0;
const BELOW_M: f32 = 5.0;
const ABOVE_M: f32 = 11.0;
/// Depth opens space up to this far from the camera, metres: beyond, its samples lie wider apart than voxels.
pub const CARVE_M: f32 = 14.0;
/// What is this near the camera is as free as the camera's own place, metres.
const BESIDE_M: f32 = 0.45;
/// How far away a place without an answer counts as looked at, metres.
const TRIED_M: f32 = 8.0;
/// A picture shows a surface from a side when it is nearer than this, metres.
const SIDE_M: f32 = 14.0;
/// A depth frame's bins across and down.
pub const BINS_X: usize = 96;
pub const BINS_Y: usize = 54;
/// How many bins around a bin of sky are looked at for what surrounds it: about 11°, a hole of 2.2 m at 7 m.
const RIM_BINS: usize = 16;
/// Nothing this far below the horizon is sky (the sine of 10°).
const NO_SKY_BELOW: f32 = 0.173_648;
/// The headings what lies under the horizon is counted in, how many bins there say something of one, and which share of them reading
/// nothing leaves it without depth: past the edge of a place, one in five and more; elsewhere hardly any.
const HEADINGS: usize = 24;
const LEAST_LOW: u32 = 60;
const EMPTY_SHARE: u32 = 5;
/// A voxel's surface is one when no more than this many times as many frames looked through it: one frame's stray samples, torn
/// off an edge, are no wall.
const TORN_OFF: u16 = 3;
/// Evidence a voxel needs to be solid: two samples of one frame, or one of two.
const LEAST_HIT: u8 = 2;
/// The compass sectors a surface is seen from.
pub const SECTORS: usize = 8;

/// Where a body stood: free whatever depth says.
const STOOD: u8 = 1;
/// A surface something better than depth has shown.
const PROVEN: u8 = 2;
/// Unknown, and a picture on its way looks at it.
const EXPECTED: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Depth looked through it, or a body stood there.
    Free,
    Solid,
    Unknown,
}

/// One depth frame, in bins.
#[derive(Clone, Debug)]
pub struct DepthFrame {
    pub eye: V,
    pub right: V,
    pub up: V,
    pub forward: V,
    /// P00, P11, P02, P12.
    pub projection: [f32; 4],
    /// How far each bin is free, eye depth, metres: up to its second nearest sample (one sample on a silhouette's edge can read anywhere
    /// between the thing and the wall behind it), or for sky up to what surrounds it. NaN: nothing is known.
    free: Vec<f32>,
    /// The samples' surfaces.
    points: Vec<V>,
    /// Bins that read anything, and those of them that read nothing where no sky can be.
    read: u32,
    below: u32,
    /// By heading: the bins well under the horizon that read anything, and those of them that read nothing.
    low: [[u32; 2]; HEADINGS],
    /// Bins well over the horizon that read anything, and those of them with nothing but sky.
    high: u32,
    sky: u32,
}

impl DepthFrame {
    /// A frame from its samples: each where it lies in the picture (0 to 1 from the left, from the top) and its eye depth, metres, infinite
    /// for "nothing there". Samples that could not be read are left out.
    pub fn new(axes: [V; 3], eye: V, projection: [f32; 4], samples: impl IntoIterator<Item = ([f32; 2], f32)>) -> Self {
        let [right, up, forward] = axes;
        let mut near = vec![(f32::INFINITY, f32::INFINITY, 0u16); BINS_X * BINS_Y];
        let mut points = Vec::new();
        let [p00, p11, p02, p12] = projection;
        for ([u, v], z) in samples {
            if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) || z.is_nan() {
                continue;
            }
            let n = &mut near[(v * BINS_Y as f32) as usize * BINS_X + (u * BINS_X as f32) as usize];
            n.2 += 1;
            if z < n.0 {
                (n.0, n.1) = (z, n.0);
            } else if z < n.1 {
                n.1 = z;
            }
            if z < CARVE_M * 1.5 {
                let x = (u - 0.5 * (1.0 - p02)) * 2.0 / p00 * z;
                let y = -(v - 0.5 * (1.0 + p12)) * 2.0 / p11 * z;
                points.push(std::array::from_fn(|k| eye[k] + right[k] * x + up[k] * y + forward[k] * z));
            }
        }
        let read: Vec<f32> = near
            .iter()
            .map(|n| {
                if n.2 == 0 {
                    f32::NAN
                } else if n.2 == 1 {
                    n.0
                } else {
                    n.1
                }
            })
            .collect();
        let mut free = read.clone();
        let (mut below, mut high, mut sky) = (0, 0, 0);
        let mut low = [[0; 2]; HEADINGS];
        for by in 0..BINS_Y {
            for bx in 0..BINS_X {
                let bin = by * BINS_X + bx;
                if read[bin].is_nan() {
                    continue;
                }
                let (u, v) = ((bx as f32 + 0.5) / BINS_X as f32, (by as f32 + 0.5) / BINS_Y as f32);
                let (x, y) = ((u - 0.5 * (1.0 - p02)) * 2.0 / p00, -(v - 0.5 * (1.0 + p12)) * 2.0 / p11);
                let d: V = std::array::from_fn(|k| right[k] * x + up[k] * y + forward[k]);
                let over = d[1] > NO_SKY_BELOW * length(d);
                high += u32::from(over);
                let under = d[1] < -NO_SKY_BELOW * length(d);
                if under {
                    let [looked, empty] = &mut low[heading(d[0], d[2])];
                    *looked += 1;
                    *empty += u32::from(read[bin].is_infinite());
                }
                if !read[bin].is_infinite() {
                    continue;
                }
                sky += u32::from(over);
                if under {
                    free[bin] = f32::NAN;
                    below += 1;
                    continue;
                }
                // Real open sky has nothing close around it; a hole in a wall does, and vouches for nothing past that wall.
                let mut rim = f32::INFINITY;
                for ny in by.saturating_sub(RIM_BINS)..(by + RIM_BINS + 1).min(BINS_Y) {
                    for z in &read[ny * BINS_X + bx.saturating_sub(RIM_BINS)..ny * BINS_X + (bx + RIM_BINS + 1).min(BINS_X)] {
                        rim = rim.min(*z);
                    }
                }
                free[bin] = rim;
            }
        }
        let read = near.iter().filter(|n| n.2 > 0).count() as u32;
        // A frame of nothing at all says nothing: it may be the sky, or a world that writes no depth.
        if points.is_empty() {
            free.fill(f32::NAN);
        }
        Self { eye, right, up, forward, projection, free, points, read, below, low, high, sky }
    }

    /// The surfaces its samples lie on.
    pub fn points(&self) -> &[V] {
        &self.points
    }

    /// Whether this frame says anything at all.
    pub fn is_blank(&self) -> bool {
        self.points.is_empty()
    }
}

/// The place around the player.
pub struct Map {
    lo: V,
    dims: [usize; 3],
    /// Frames that looked through a voxel, and samples on it, saturated.
    free: Vec<u8>,
    hit: Vec<u8>,
    marks: Vec<u8>,
    /// The compass sectors its surface was seen from, a bit each.
    sides: Vec<u8>,
    /// Frames that looked here and could not tell: what they did not say another look will not either.
    tried: Vec<u8>,
    /// Bodies whose own surface is no wall: their middle, half their width, and from where to where they reach up.
    bodies: Vec<(V, f32, [f32; 2])>,
    pub frames: usize,
    read: u64,
    below: u64,
    low: [[u32; 2]; HEADINGS],
    high: u64,
    sky: u64,
    /// The voxels marked [`EXPECTED`], and the frames there were then.
    expected: VecDeque<(u32, u32)>,
}

impl Map {
    pub fn new(around: V) -> Self {
        let lo = [around[0] - AROUND_M, around[1] - BELOW_M, around[2] - AROUND_M].map(|v| (v / VOXEL).floor() * VOXEL);
        let side = (2.0 * AROUND_M / VOXEL) as usize + 1;
        let dims = [side, ((BELOW_M + ABOVE_M) / VOXEL) as usize + 1, side];
        let n = dims[0] * dims[1] * dims[2];
        Self {
            lo,
            dims,
            free: vec![0; n],
            hit: vec![0; n],
            marks: vec![0; n],
            sides: vec![0; n],
            tried: vec![0; n],
            bodies: Vec::new(),
            frames: 0,
            read: 0,
            below: 0,
            low: [[0; 2]; HEADINGS],
            high: 0,
            sky: 0,
            expected: VecDeque::new(),
        }
    }

    pub fn dims(&self) -> [usize; 3] {
        self.dims
    }

    pub(crate) fn len(&self) -> usize {
        self.free.len()
    }

    /// Voxels lie column by column: up first, then along z, then x.
    pub(crate) fn index(&self, i: [usize; 3]) -> usize {
        (i[0] * self.dims[2] + i[2]) * self.dims[1] + i[1]
    }

    pub(crate) fn voxel(&self, p: V) -> Option<[usize; 3]> {
        let mut out = [0; 3];
        for k in 0..3 {
            let v = (p[k] - self.lo[k]) / VOXEL;
            if !(v >= 0.0 && (v as usize) < self.dims[k]) {
                return None;
            }
            out[k] = v as usize;
        }
        Some(out)
    }

    pub(crate) fn centre(&self, i: [usize; 3]) -> V {
        [0, 1, 2].map(|k| self.lo[k] + (i[k] as f32 + 0.5) * VOXEL)
    }

    pub(crate) fn kind(&self, i: usize) -> Kind {
        if self.marks[i] & STOOD != 0 {
            Kind::Free
        } else if self.marks[i] & PROVEN != 0 || (self.hit[i] >= LEAST_HIT && u16::from(self.free[i]) < TORN_OFF * u16::from(self.hit[i])) {
            Kind::Solid
        } else if self.free[i] > 0 {
            Kind::Free
        } else {
            Kind::Unknown
        }
    }

    /// The middle of every solid voxel.
    pub fn solids(&self) -> impl Iterator<Item = V> + '_ {
        let [_, dy, dz] = self.dims;
        (0..self.len()).filter(|&i| self.kind(i) == Kind::Solid).map(move |i| self.centre([i / (dy * dz), i % dy, i / dy % dz]))
    }

    /// Whether this world writes no depth for what it draws: much of it reads as nothing where no sky can be, whichever way one looks.
    /// "Nothing there" is no sky anywhere then, and opens nothing. Past the edge of a place, on some sides only, depth says all the rest:
    /// half of the ways for who stands right at it, three quarters at its corner.
    pub fn blind(&self) -> bool {
        let looked = self.low.iter().filter(|[looked, _]| *looked >= LEAST_LOW).count();
        self.below * 20 >= self.read && 4 * (0..HEADINGS).filter(|h| self.empty(*h)).count() > 3 * looked
    }

    /// Whether depth reads nothing under the horizon this way: the place ends there, or draws without depth. No sky there either.
    fn empty(&self, heading: usize) -> bool {
        let [looked, empty] = self.low[heading];
        looked >= LEAST_LOW && empty * EMPTY_SHARE >= looked
    }

    /// How much of what lies over the horizon is open sky, 0 to 1: there is little to look for up there then.
    pub fn sky(&self) -> f32 {
        self.sky as f32 / self.high.max(1) as f32
    }

    /// What is at a place; beyond the map, nobody knows.
    pub fn at(&self, p: V) -> Kind {
        self.voxel(p).map_or(Kind::Unknown, |i| self.kind(self.index(i)))
    }

    /// The sides a voxel's surface was seen from.
    pub(crate) fn sides(&self, i: usize) -> u8 {
        self.sides[i]
    }

    /// Whether frames looked at this voxel and depth said nothing of it.
    pub(crate) fn tried(&self, i: usize) -> bool {
        self.tried[i] >= 2
    }

    /// Where a body stands or stood, `feet` to `top`: free, and what depth measures of that body is no wall. The better evidence for
    /// where one can be, and in a world without depth the only one.
    pub fn stood(&mut self, feet: V, top: f32) {
        const HALF: f32 = 0.35;
        if self.bodies.iter().any(|(b, _, _)| length(sub(*b, feet)) < 0.1) {
            return;
        }
        self.bodies.push((feet, HALF, [feet[1] + 0.1, top]));
        self.each_near(feet, HALF, [feet[1] + 0.15, top], |map, i| map.marks[i] |= STOOD);
    }

    /// A straight way taken as free where nothing is known of it: any surface depth measures on it counts for more.
    pub fn went(&mut self, from: V, to: V) {
        let d = sub(to, from);
        let steps = (length(d) / (0.5 * VOXEL)).ceil().max(1.0);
        for s in 0..=steps as usize {
            if let Some(v) = self.voxel(along(from, d, s as f32 / steps)) {
                let i = self.index(v);
                self.free[i] = self.free[i].max(1);
            }
        }
    }

    /// What a picture from this pose shows or is about to: the surfaces known in it are seen from there, and the unknown places it
    /// looks at first are being looked at.
    pub fn looks(&mut self, axes: [V; 3], eye: V, tangents: [f32; 2]) {
        const RAYS: [i32; 2] = [10, 6];
        let [right, up, forward] = axes;
        for a in -RAYS[0]..=RAYS[0] {
            for b in -RAYS[1]..=RAYS[1] {
                let (x, y) = (a as f32 / RAYS[0] as f32 * tangents[0], b as f32 / RAYS[1] as f32 * tangents[1]);
                let d: V = std::array::from_fn(|k| forward[k] + right[k] * x + up[k] * y);
                let l = length(d);
                let d = d.map(|v| v / l);
                let (mut t, mut unknown) = (VOXEL, 0);
                while t < CARVE_M && unknown < 8 {
                    let p = along(eye, d, t);
                    let Some(v) = self.voxel(p) else { break };
                    let i = self.index(v);
                    match self.kind(i) {
                        Kind::Solid => {
                            if t < SIDE_M {
                                self.sides[i] |= 1 << sector(p, eye);
                            }
                            break;
                        }
                        Kind::Unknown => {
                            if self.marks[i] & EXPECTED == 0 {
                                self.marks[i] |= EXPECTED;
                                self.expected.push_back((i as u32, self.frames as u32));
                            }
                            unknown += 1;
                        }
                        Kind::Free => {}
                    }
                    t += VOXEL;
                }
            }
        }
    }

    /// Whether a picture already taken or planned looks at this unknown voxel.
    pub(crate) fn expected(&self, i: usize) -> bool {
        self.marks[i] & EXPECTED != 0
    }

    fn each_near(&mut self, at: V, half: f32, heights: [f32; 2], mut f: impl FnMut(&mut Self, usize)) {
        let reach = (half / VOXEL).ceil() as i32;
        for dx in -reach..=reach {
            for dz in -reach..=reach {
                let (x, z) = (at[0] + dx as f32 * VOXEL, at[2] + dz as f32 * VOXEL);
                if (x - at[0]).powi(2) + (z - at[2]).powi(2) > half * half {
                    continue;
                }
                let mut y = heights[0];
                while y <= heights[1] {
                    if let Some(v) = self.voxel([x, y, z]) {
                        let i = self.index(v);
                        f(self, i);
                    }
                    y += VOXEL;
                }
            }
        }
    }

    /// A surface seen by something better than depth, at `p`: solid from now on, however many depth frames look through it.
    pub fn solid(&mut self, p: V) {
        if let Some(v) = self.voxel(p) {
            let i = self.index(v);
            self.marks[i] |= PROVEN;
        }
    }

    /// Both counts of a voxel stay what they are to each other however long it is looked at: the stray samples on a door's edge never
    /// add up to a wall because the frames that look through it ran out of numbers.
    fn keep_room(&mut self, i: usize) {
        if self.free[i] == u8::MAX || self.hit[i] == u8::MAX {
            self.free[i] /= 2;
            self.hit[i] /= 2;
        }
    }

    /// Takes a depth frame in.
    pub fn add(&mut self, frame: &DepthFrame) {
        self.frames += 1;
        self.read += u64::from(frame.read);
        self.below += u64::from(frame.below);
        for (all, new) in self.low.iter_mut().zip(frame.low) {
            *all = [all[0] + new[0], all[1] + new[1]];
        }
        self.high += u64::from(frame.high);
        self.sky += u64::from(frame.sky);
        // What was expected two frames ago has come, or did not.
        while let Some(&(i, _)) = self.expected.front().filter(|(_, then)| then + 3 <= self.frames as u32) {
            self.marks[i as usize] &= !EXPECTED;
            self.expected.pop_front();
        }
        let blind = self.blind();
        let no_sky: [bool; HEADINGS] = std::array::from_fn(|h| blind || self.empty(h));
        for p in &frame.points {
            if self.bodies.iter().any(|(b, half, up)| (p[0] - b[0]).powi(2) + (p[2] - b[2]).powi(2) < half * half && p[1] > up[0] && p[1] < up[1]) {
                continue;
            }
            let Some(v) = self.voxel(*p) else { continue };
            let i = self.index(v);
            self.hit[i] += 1;
            self.keep_room(i);
        }
        // Everything in the frame up to how far its bin is free. The box around what it can see, column by column.
        let [p00, p11, p02, p12] = frame.projection;
        let (mut lo, mut hi) = (frame.eye, frame.eye);
        for (u, v) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let (x, y) = ((u - 0.5 * (1.0 - p02)) * 2.0 / p00, -(v - 0.5 * (1.0 + p12)) * 2.0 / p11);
            for k in 0..3 {
                let c = frame.eye[k] + (frame.right[k] * x + frame.up[k] * y + frame.forward[k]) * CARVE_M;
                (lo[k], hi[k]) = (lo[k].min(c), hi[k].max(c));
            }
        }
        let from: [usize; 3] = std::array::from_fn(|k| (((lo[k] - self.lo[k]) / VOXEL).floor().max(0.0)) as usize);
        let to: [usize; 3] = std::array::from_fn(|k| ((((hi[k] - self.lo[k]) / VOXEL).ceil().max(0.0)) as usize).min(self.dims[k]));
        let rise = VOXEL;
        let (dz, du, dv) = (frame.forward[1] * rise, 0.5 * p00 * frame.right[1] * rise, -0.5 * p11 * frame.up[1] * rise);
        let (cu, cv) = (0.5 * (1.0 - p02), 0.5 * (1.0 + p12));
        for x in from[0]..to[0] {
            for zi in from[2]..to[2] {
                let c = self.centre([x, from[1], zi]);
                let rel = sub(c, frame.eye);
                if rel[0] * rel[0] + rel[2] * rel[2] > CARVE_M * CARVE_M * 1.7 {
                    continue;
                }
                let (mut z, mut un, mut vn) = (dot(rel, frame.forward), 0.5 * p00 * dot(rel, frame.right), -0.5 * p11 * dot(rel, frame.up));
                let column = self.index([x, 0, zi]);
                let no_sky = no_sky[heading(rel[0], rel[2])];
                for y in from[1]..to[1] {
                    if z > 0.1 && z < CARVE_M {
                        let (u, v) = (un / z + cu, vn / z + cv);
                        if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                            let free = frame.free[(v * BINS_Y as f32) as usize * BINS_X + (u * BINS_X as f32) as usize];
                            if free.is_nan() || (no_sky && !(free < f32::INFINITY && z < free)) {
                                if z < TRIED_M {
                                    self.tried[column + y] = self.tried[column + y].saturating_add(1);
                                }
                            } else if z < free - 0.12 - 0.02 * z {
                                let i = column + y;
                                self.free[i] += 1;
                                self.keep_room(i);
                            } else if z < free + VOXEL && z < TRIED_M {
                                // Right at the surface: too near it to be called free, and nothing more will ever be read of it.
                                self.tried[column + y] = self.tried[column + y].saturating_add(1);
                            }
                        }
                    }
                    (z, un, vn) = (z + dz, un + du, vn + dv);
                }
            }
        }
        // Where the camera is, it can be, unless it stands in something, and so is what lies right beside it: over and under the picture's
        // edges no frame ever says so.
        let reach = (BESIDE_M / VOXEL).ceil() as i32;
        for x in -reach..=reach {
            for y in -reach..=reach {
                for z in -reach..=reach {
                    let d = [x, y, z].map(|k| k as f32 * VOXEL);
                    if length(d) > BESIDE_M {
                        continue;
                    }
                    let p = std::array::from_fn(|k| frame.eye[k] + d[k]);
                    if let Some(i) = self.voxel(p).map(|v| self.index(v)).filter(|&i| self.hit[i] == 0) {
                        self.free[i] = self.free[i].max(1);
                    }
                }
            }
        }
    }

    /// Whether a camera can be in this voxel: free, and nothing solid beside it any way.
    pub(crate) fn clear(&self, v: [usize; 3]) -> bool {
        if self.kind(self.index(v)) != Kind::Free {
            return false;
        }
        if (0..3).any(|k| v[k] == 0 || v[k] + 1 >= self.dims[k]) {
            return false;
        }
        for x in v[0] - 1..=v[0] + 1 {
            for z in v[2] - 1..=v[2] + 1 {
                for y in v[1] - 1..=v[1] + 1 {
                    if self.kind(self.index([x, y, z])) == Kind::Solid {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Whether a camera can be at a place.
    pub fn clear_at(&self, p: V) -> bool {
        self.voxel(p).is_some_and(|v| self.clear(v))
    }

    /// Whether a camera can go straight from one place to another.
    pub fn line_clear(&self, a: V, b: V) -> bool {
        self.line(a, b, |v| self.clear(v))
    }

    /// Whether something solid stands between two places.
    pub fn solid_between(&self, a: V, b: V) -> bool {
        !self.line(a, b, |v| self.kind(self.index(v)) != Kind::Solid)
    }

    /// Whether depth has looked all the way through from one place to another.
    pub fn all_free(&self, a: V, b: V) -> bool {
        self.line(a, b, |v| self.kind(self.index(v)) == Kind::Free)
    }

    fn line(&self, a: V, b: V, ok: impl Fn([usize; 3]) -> bool) -> bool {
        let d = sub(b, a);
        let steps = (length(d) / (0.5 * VOXEL)).ceil().max(1.0);
        let mut last = [usize::MAX; 3];
        for s in 0..=steps as usize {
            let Some(v) = self.voxel(along(a, d, s as f32 / steps)) else { return false };
            if v != last && !ok(v) {
                return false;
            }
            last = v;
        }
        true
    }
}

/// The compass sector `from` lies in, seen from `p`.
pub(crate) fn sector(p: V, from: V) -> usize {
    let a = (from[0] - p[0]).atan2(from[2] - p[2]) / std::f32::consts::TAU;
    ((a.rem_euclid(1.0) * SECTORS as f32) as usize).min(SECTORS - 1)
}

/// Which of the [`HEADINGS`] a direction lies in.
fn heading(x: f32, z: f32) -> usize {
    ((x.atan2(z) / std::f32::consts::TAU).rem_euclid(1.0) * HEADINGS as f32) as usize % HEADINGS
}
