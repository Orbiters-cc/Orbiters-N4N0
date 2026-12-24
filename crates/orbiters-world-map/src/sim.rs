//! Simulated worlds: boxes, what depth and pictures show of them from anywhere, and what a flight through one was worth. They check the
//! logic of a flight, not VRChat.

use crate::{along, axes, dot, length, place, sub, DepthFrame, Pose, V};
use std::collections::{HashMap, HashSet, VecDeque};

/// VRChat's camera at its usual zoom.
pub const PROJECTION: [f32; 4] = [1.2857, 2.2857, 0.0, 0.0];
/// Frames a second the stream gives in a flight, every how many of them is a depth frame, and poses a second.
pub const FRAMES: f32 = 37.0;
pub const DEPTH_EVERY: usize = 4;
pub const RATE: u32 = 90;
/// From a depth frame's moment to its use, seconds.
pub const LATENCY_S: f32 = 0.12;
/// Surfaces farther than this from a camera are not counted as seen, nor those farther than [`WITHIN_M`] from the player.
const SEEN_M: f32 = 12.0;
pub const WITHIN_M: f32 = 14.0;
/// The player's surroundings.
pub const NEAR_M: f32 = 5.0;

#[derive(Clone, Copy, Debug)]
pub struct Solid {
    pub lo: V,
    pub hi: V,
    /// It is in the depth texture. A sign without a shadow pass is not: depth says what is behind it.
    pub depth: bool,
}

pub struct World {
    pub name: &'static str,
    pub solids: Vec<Solid>,
    /// The player's head: always in the accessible part.
    pub player: V,
    pub start: Pose,
    /// It writes no depth at all.
    pub no_depth: bool,
}

/// A patch of surface.
#[derive(Clone, Copy, Debug)]
pub struct Patch {
    pub at: V,
    pub normal: V,
    pub near: bool,
}

fn solid(lo: V, hi: V) -> Solid {
    Solid { lo, hi, depth: true }
}

/// A room's walls, floor and ceiling around its inside, 20 cm thick, with gaps in the walls along x (`doors`: which wall, 0 at the low z and
/// 1 at the high one, from and to along x; up to 2.1 m).
fn room(out: &mut Vec<Solid>, lo: V, hi: V, doors: &[(usize, f32, f32)]) {
    const T: f32 = 0.2;
    out.push(solid([lo[0] - T, lo[1] - T, lo[2] - T], [hi[0] + T, lo[1], hi[2] + T]));
    out.push(solid([lo[0] - T, hi[1], lo[2] - T], [hi[0] + T, hi[1] + T, hi[2] + T]));
    out.push(solid([lo[0] - T, lo[1], lo[2] - T], [lo[0], hi[1], hi[2] + T]));
    out.push(solid([hi[0], lo[1], lo[2] - T], [hi[0] + T, hi[1], hi[2] + T]));
    for side in 0..2 {
        let (z0, z1) = if side == 0 { (lo[2] - T, lo[2]) } else { (hi[2], hi[2] + T) };
        let mut from = lo[0];
        let mut gaps: Vec<_> = doors.iter().filter(|d| d.0 == side).collect();
        gaps.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (_, a, b) in gaps {
            out.push(solid([from, lo[1], z0], [*a, hi[1], z1]));
            out.push(solid([*a, lo[1] + 2.1, z0], [*b, hi[1], z1]));
            from = *b;
        }
        out.push(solid([from, lo[1], z0], [hi[0], hi[1], z1]));
    }
}

const EYE: f32 = 1.6;

fn furnished() -> Vec<Solid> {
    let mut s = Vec::new();
    room(&mut s, [-5.0, 0.0, -4.0], [5.0, 3.0, 4.0], &[]);
    // A table, a counter with a back, a shelf standing in the room, a pillar.
    s.push(solid([-1.0, 0.7, -0.6], [1.0, 0.8, 0.6]));
    s.push(solid([2.5, 0.0, 1.5], [4.5, 1.1, 2.0]));
    s.push(solid([-3.0, 0.0, 1.0], [-2.7, 2.2, 3.2]));
    s.push(solid([2.0, 0.0, -2.5], [2.5, 3.0, -2.0]));
    s
}

impl World {
    /// One closed room, the player in its middle.
    pub fn closed_room() -> Self {
        Self { name: "closed room", solids: furnished(), player: [0.3, EYE, -1.6], start: [0.0, EYE, -1.2, 5.0, 0.0, 0.0], no_depth: false }
    }

    /// The same room from its corner, looking into the corner.
    pub fn corner() -> Self {
        Self { name: "corner", solids: furnished(), player: [-4.2, EYE, -3.2], start: [-4.5, EYE, -3.5, 5.0, 225.0, 0.0], no_depth: false }
    }

    /// Three rooms along x and one behind, joined by doors; the player in the first.
    pub fn rooms() -> Self {
        let mut s = Vec::new();
        room(&mut s, [-4.0, 0.0, -3.0], [4.0, 3.0, 3.0], &[(1, 2.0, 3.1)]);
        room(&mut s, [-4.0, 0.0, 3.2], [6.0, 3.0, 9.0], &[(0, 2.0, 3.1)]);
        s.push(solid([-0.1, 0.0, 3.2], [0.1, 3.0, 7.6]));
        s.push(solid([-2.0, 0.0, -1.0], [-1.0, 0.9, 1.0]));
        Self { name: "rooms", solids: s, player: [-2.8, EYE, -2.0], start: [-2.5, EYE, -1.7, 5.0, 45.0, 0.0], no_depth: false }
    }

    /// A hall whose player stands behind a large sign two metres ahead; the rest of the hall lies behind it.
    pub fn behind_a_sign(depth: bool) -> Self {
        let mut s = Vec::new();
        room(&mut s, [-6.0, 0.0, -3.0], [6.0, 4.0, 9.0], &[]);
        s.push(Solid { lo: [-2.5, 0.2, 0.5], hi: [2.5, 3.0, 0.55], depth });
        s.push(solid([-4.0, 0.0, 5.0], [-2.0, 1.2, 6.0]));
        s.push(solid([2.0, 0.0, 3.5], [3.0, 2.4, 4.0]));
        let name = if depth { "behind a sign" } else { "behind a sign, depth looks through it" };
        Self { name, solids: s, player: [0.2, EYE, -1.8], start: [0.0, EYE, -1.5, 5.0, 0.0, 0.0], no_depth: false }
    }

    /// Open ground with houses, walls and trees.
    pub fn open() -> Self {
        let mut s = vec![solid([-60.0, -0.5, -60.0], [60.0, 0.0, 60.0])];
        s.push(solid([4.0, 0.0, 3.0], [9.0, 4.0, 8.0]));
        s.push(solid([-9.0, 0.0, 2.0], [-4.0, 3.0, 5.0]));
        s.push(solid([-3.0, 0.0, 6.5], [2.5, 1.8, 6.8]));
        s.push(solid([-2.0, 0.0, -7.0], [6.0, 3.5, -6.0]));
        for (x, z) in [(2.0, 2.5), (-3.0, -3.0), (6.0, -2.0), (-6.5, -4.0), (0.0, 10.0)] {
            s.push(solid([x - 0.2, 0.0, z - 0.2], [x + 0.2, 2.2, z + 0.2]));
            s.push(solid([x - 0.9, 2.2, z - 0.9], [x + 0.9, 3.6, z + 0.9]));
        }
        Self { name: "open", solids: s, player: [0.2, EYE, -0.4], start: [0.0, EYE, 0.0, 5.0, 0.0, 0.0], no_depth: false }
    }

    /// A gallery of free-standing panels, none of them in the depth texture.
    pub fn signs() -> Self {
        let mut s = Vec::new();
        room(&mut s, [-6.0, 0.0, -6.0], [6.0, 3.5, 6.0], &[]);
        for (x, z, along_x) in [(0.0f32, 2.0f32, true), (3.0, 0.5, false), (-3.0, 0.0, false), (0.5, -3.2, true), (-3.5, 3.6, true), (3.6, 3.8, true)] {
            let (hx, hz) = if along_x { (1.1, 0.02) } else { (0.02, 1.1) };
            s.push(Solid { lo: [x - hx, 0.4, z - hz], hi: [x + hx, 2.4, z + hz], depth: false });
        }
        Self { name: "signs without depth", solids: s, player: [0.3, EYE, -0.6], start: [0.0, EYE, -0.3, 5.0, 0.0, 0.0], no_depth: false }
    }

    /// The closed room with the camera left outside, behind its wall, in a world with ground around.
    pub fn camera_outside() -> Self {
        let mut s = furnished();
        s.push(solid([-60.0, -0.5, -60.0], [60.0, -0.2, 60.0]));
        s.push(solid([-12.0, -0.2, -3.0], [-9.0, 3.0, 3.0]));
        Self { name: "camera outside", solids: s, player: [-3.5, EYE, -1.0], start: [-7.0, EYE, -1.0, 5.0, 90.0, 0.0], no_depth: false }
    }

    /// The closed room in a world that writes no depth.
    pub fn without_depth() -> Self {
        Self { name: "no depth", no_depth: true, ..Self::closed_room() }
    }

    /// The edge of a place: the ground ends two metres behind the player, and past it there is nothing to read, over or under the horizon.
    pub fn edge() -> Self {
        let mut s = Self::open().solids;
        s[0] = solid([-60.0, -0.5, -2.4], [60.0, 0.0, 60.0]);
        s.retain(|s| s.hi[2] > -2.4);
        Self { name: "edge", solids: s, player: [0.2, EYE, -0.4], start: [0.0, EYE, 0.0, 5.0, 180.0, 0.0], no_depth: false }
    }

    /// A furnished room made up from a number: its size, a wall across it with a door or not, boxes and panels (some of them not in the depth
    /// texture), and the player anywhere in it.
    pub fn made_up(seed: u64) -> Self {
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut any = |from: f32, to: f32| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            from + (to - from) * ((state >> 40) as f32 / (1u64 << 24) as f32)
        };
        let (w, d, h) = (any(3.0, 7.0), any(3.0, 6.0), any(2.8, 4.0));
        let mut s = Vec::new();
        room(&mut s, [-w, 0.0, -d], [w, h, d], &[]);
        if any(0.0, 1.0) < 0.5 {
            let (x, door) = (any(-0.4 * w, 0.4 * w), any(-d + 0.3, d - 1.6));
            s.push(solid([x - 0.1, 0.0, -d], [x + 0.1, h, door]));
            s.push(solid([x - 0.1, 0.0, door + 1.3], [x + 0.1, h, d]));
            s.push(solid([x - 0.1, 2.2, door], [x + 0.1, h, door + 1.3]));
        }
        for _ in 0..any(2.0, 6.0) as usize {
            let (x, z, a, b, top) = (any(-w, w), any(-d, d), any(0.2, 0.9), any(0.2, 0.9), any(0.5, 2.4));
            s.push(solid([(x - a).max(-w), 0.0, (z - b).max(-d)], [(x + a).min(w), top, (z + b).min(d)]));
        }
        for _ in 0..any(0.0, 5.0) as usize {
            let (x, z, half) = (any(1.0 - w, w - 1.0), any(1.0 - d, d - 1.0), any(0.5, 1.3));
            let (hx, hz) = if any(0.0, 1.0) < 0.5 { (half, 0.03) } else { (0.03, half) };
            s.push(Solid { lo: [x - hx, 0.4, z - hz], hi: [x + hx, 2.4, z + hz], depth: any(0.0, 1.0) < 0.5 });
        }
        let mut world = Self { name: "made up", solids: s, player: [0.0; 3], start: [0.0; 6], no_depth: false };
        loop {
            world.player = [any(-w, w), EYE, any(-d, d)];
            let a = any(0.0, std::f32::consts::TAU);
            let c = [world.player[0] + 0.5 * a.sin(), EYE, world.player[2] + 0.5 * a.cos()];
            world.start = [c[0], c[1], c[2], 5.0, any(-180.0, 180.0), 0.0];
            if !world.inside(world.player, 0.35) && !world.inside(c, 0.25) && world.trace(world.player, sub(c, world.player), false) > 1.0 {
                return world;
            }
        }
    }

    pub fn all() -> Vec<Self> {
        vec![
            Self::closed_room(),
            Self::corner(),
            Self::rooms(),
            Self::behind_a_sign(true),
            Self::behind_a_sign(false),
            Self::open(),
            Self::signs(),
            Self::camera_outside(),
        ]
    }

    /// The first surface along a ray (its distance in lengths of `d`), as depth has it or as a picture shows it.
    pub fn trace(&self, eye: V, d: V, as_depth: bool) -> f32 {
        let mut best = f32::INFINITY;
        for s in self.solids.iter().filter(|s| !as_depth || (s.depth && !self.no_depth)) {
            let (mut t0, mut t1) = (0.0f32, best);
            for k in 0..3 {
                let inv = 1.0 / if d[k].abs() < 1e-9 { 1e-9 } else { d[k] };
                let (a, b) = ((s.lo[k] - eye[k]) * inv, (s.hi[k] - eye[k]) * inv);
                (t0, t1) = (t0.max(a.min(b)), t1.min(a.max(b)));
            }
            if t0 < t1 && t0 > 0.0 {
                best = t0;
            }
        }
        best
    }

    pub fn inside(&self, p: V, margin: f32) -> bool {
        self.solids.iter().any(|s| (0..3).all(|k| p[k] > s.lo[k] - margin && p[k] < s.hi[k] + margin))
    }

    /// Samples of a depth frame from a pose, `nx` by `ny` of them.
    pub fn samples(&self, p: &Pose, nx: usize, ny: usize) -> Vec<([f32; 2], f32)> {
        let [r, u, f] = axes(p);
        let mut out = Vec::with_capacity(nx * ny);
        for y in 0..ny {
            for x in 0..nx {
                let (a, b) = ((x as f32 + 0.5) / nx as f32, (y as f32 + 0.5) / ny as f32);
                // The capture strip covers this part.
                if (0.1..0.22).contains(&b) {
                    continue;
                }
                let (sx, sy) = ((2.0 * a - 1.0) / PROJECTION[0], (1.0 - 2.0 * b) / PROJECTION[1]);
                let d: V = std::array::from_fn(|k| f[k] + r[k] * sx + u[k] * sy);
                let z = self.trace(place(p), d, true);
                out.push(([a, b], if z > 1000.0 { f32::INFINITY } else { z }));
            }
        }
        out
    }

    pub fn depth_frame(&self, p: &Pose) -> DepthFrame {
        DepthFrame::new(axes(p), place(p), PROJECTION, self.samples(p, 192, 108))
    }

    /// The surfaces that can be seen from anywhere the player or a camera beside them can get to, near enough to be worth it.
    pub fn patches(&self) -> Vec<Patch> {
        const STEP: f32 = 0.4;
        let node = |c: [i32; 3]| -> V { std::array::from_fn(|k| self.player[k] + c[k] as f32 * STEP) };
        let mut seen = HashSet::from([[0i32; 3]]);
        let mut queue = VecDeque::from([[0i32; 3]]);
        let mut places = Vec::new();
        while let Some(c) = queue.pop_front() {
            places.push(node(c));
            for (k, s) in [(0, 1), (0, -1), (1, 1), (1, -1), (2, 1), (2, -1)] {
                let mut n = c;
                n[k] += s;
                let p = node(n);
                let flat = ((p[0] - self.player[0]).powi(2) + (p[2] - self.player[2]).powi(2)).sqrt();
                if flat < WITHIN_M
                    && (-1.3..3.0).contains(&(p[1] - self.player[1]))
                    && !self.inside(p, 0.2)
                    && self.trace(node(c), sub(p, node(c)), false) > 1.0
                    && seen.insert(n)
                {
                    queue.push_back(n);
                }
            }
        }
        // From places spread over all of them.
        let mut spread: HashMap<[i32; 3], V> = HashMap::new();
        for p in places {
            spread.entry(std::array::from_fn(|k| (p[k] / 1.2).floor() as i32)).or_insert(p);
        }
        let mut spread: Vec<V> = spread.into_values().collect();
        spread.sort_by(|a, b| length(sub(*a, self.player)).total_cmp(&length(sub(*b, self.player))));
        let mut out = Vec::new();
        for (n, s) in self.solids.iter().enumerate() {
            for k in 0..3 {
                for high in [false, true] {
                    let (a, b) = ((k + 1) % 3, (k + 2) % 3);
                    let mut normal = [0.0; 3];
                    normal[k] = if high { 1.0 } else { -1.0 };
                    let steps = |j: usize| (((s.hi[j] - s.lo[j]) / 0.3).ceil() as usize).max(1);
                    for i in 0..steps(a) {
                        for j in 0..steps(b) {
                            let mut p = s.lo;
                            p[k] = if high { s.hi[k] } else { s.lo[k] };
                            p[a] += (s.hi[a] - s.lo[a]) * (i as f32 + 0.5) / steps(a) as f32;
                            p[b] += (s.hi[b] - s.lo[b]) * (j as f32 + 0.5) / steps(b) as f32;
                            let flat = ((p[0] - self.player[0]).powi(2) + (p[2] - self.player[2]).powi(2)).sqrt();
                            let covered =
                                self.solids.iter().enumerate().any(|(m, o)| m != n && (0..3).all(|k| p[k] >= o.lo[k] - 1e-3 && p[k] <= o.hi[k] + 1e-3));
                            if flat > WITHIN_M || covered {
                                continue;
                            }
                            let patch = Patch { at: p, normal, near: flat < NEAR_M };
                            if spread.iter().any(|e| self.shows(*e, &patch)) {
                                out.push(patch);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// Whether a patch can be seen from a place, looking right at it.
    fn shows(&self, eye: V, patch: &Patch) -> bool {
        let d = sub(eye, patch.at);
        let l = length(d);
        // Not at a slant too flat to show anything.
        l < SEEN_M && dot(d, patch.normal) > 0.1 * l && self.trace(eye, sub(along(patch.at, patch.normal, 0.01), eye), false) >= 0.999
    }
}

fn in_frame(p: &Pose, at: V) -> bool {
    let [r, u, f] = axes(p);
    let d = sub(at, place(p));
    let z = dot(d, f);
    let (x, y) = (dot(d, r) * PROJECTION[0], dot(d, u) * PROJECTION[1]);
    z > 0.1 && x.abs() < z && y.abs() < z
}

impl std::fmt::Display for Score {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let p = |v: f32| (v * 100.0).round();
        write!(f, "{:.1} s | near {:3} held {:3} | all {:3} held {:3} rig {:3} | in walls {} outside {} | overlap {:3} least {:3} | {:4.1} m/s {:5.0} m/s2 {:4.0} deg/s", self.seconds, p(self.near), p(self.near_held), p(self.seen), p(self.held), p(self.with_rig), self.in_walls, self.outside, p(self.overlap), p(self.overlap_least), self.speed, self.accel, self.turn)
    }
}

/// What a flight was worth.
#[derive(Clone, Copy, Debug, Default)]
pub struct Score {
    pub seconds: f32,
    /// The share of the reachable surface the pictures showed, all of it and within [`NEAR_M`] of the player, and with the rig's
    /// views too.
    pub seen: f32,
    pub near: f32,
    pub with_rig: f32,
    /// The share of the player's surroundings shown by 5 pictures or more, from two places at least 10° apart: what a reconstruction
    /// holds together.
    pub near_held: f32,
    pub held: f32,
    /// Poses in something solid or beyond a wall from the player's side.
    pub in_walls: usize,
    pub outside: usize,
    /// What a picture has in common with the one before: the least, and what nine in ten have more of.
    pub overlap_least: f32,
    pub overlap: f32,
    /// Metres a second, metres a second squared, degrees a second: the most.
    pub speed: f32,
    pub accel: f32,
    pub turn: f32,
}

impl World {
    /// Scores a flight's poses ([`RATE`] a second), each with whether the rig went with it. `skip`: poses at the start the same for all.
    pub fn score(&self, patches: &[Patch], poses: &[(Pose, bool)], skip: usize) -> Score {
        let n = patches.len().max(1);
        let mut views = vec![(0u32, None::<V>, false); patches.len()];
        let mut rig = vec![false; patches.len()];
        let mut before: Option<Vec<bool>> = None;
        let mut overlaps = Vec::new();
        let frames = (poses.len() as f32 / RATE as f32 * FRAMES) as usize;
        for k in 0..frames {
            if k % DEPTH_EVERY == DEPTH_EVERY - 1 {
                continue;
            }
            let (p, with_rig) = poses[((k as f32 / FRAMES * RATE as f32) as usize).min(poses.len() - 1)];
            let eye = place(&p);
            let with_rig = with_rig && k % 2 == 0;
            let mut now = vec![false; patches.len()];
            if !self.inside(eye, 0.0) {
                for (i, patch) in patches.iter().enumerate() {
                    let framed = in_frame(&p, patch.at);
                    if (framed || (with_rig && !rig[i])) && self.shows(eye, patch) {
                        rig[i] |= with_rig;
                        if framed {
                            now[i] = true;
                            let v = &mut views[i];
                            v.0 += 1;
                            match v.1 {
                                None => v.1 = Some(eye),
                                Some(first) => {
                                    let (a, b) = (sub(first, patch.at), sub(eye, patch.at));
                                    v.2 |= dot(a, b) < 10f32.to_radians().cos() * length(a) * length(b);
                                }
                            }
                        }
                    }
                }
            }
            if let Some(before) = &before {
                let mine = now.iter().filter(|s| **s).count();
                let both = now.iter().zip(before).filter(|(a, b)| **a && **b).count();
                if k as f32 / FRAMES * RATE as f32 > skip as f32 {
                    overlaps.push(both as f32 / mine.max(1) as f32);
                }
            }
            before = Some(now);
        }
        overlaps.sort_by(f32::total_cmp);
        let share = |f: &dyn Fn(usize) -> bool, of: &dyn Fn(usize) -> bool| {
            let all = (0..patches.len()).filter(|i| of(*i)).count().max(1);
            (0..patches.len()).filter(|i| of(*i) && f(*i)).count() as f32 / all as f32
        };
        let near = |i: usize| patches[i].near;
        let held = |i: usize| views[i].0 >= 5 && views[i].2;
        let mut s = Score {
            seconds: poses.len() as f32 / RATE as f32,
            seen: views.iter().filter(|v| v.0 > 0).count() as f32 / n as f32,
            near: share(&|i| views[i].0 > 0, &near),
            with_rig: (0..patches.len()).filter(|i| views[*i].0 > 0 || rig[*i]).count() as f32 / n as f32,
            near_held: share(&held, &near),
            held: share(&held, &|_| true),
            in_walls: poses.iter().filter(|p| self.inside(place(&p.0), 0.0)).count(),
            outside: poses.iter().filter(|p| !self.reachable(place(&p.0))).count(),
            overlap_least: overlaps.first().copied().unwrap_or(1.0),
            overlap: overlaps.get(overlaps.len() / 10).copied().unwrap_or(1.0),
            ..Default::default()
        };
        let mut v0: Option<V> = None;
        for w in poses[skip.min(poses.len())..].windows(2) {
            let v = sub(place(&w[1].0), place(&w[0].0)).map(|c| c * RATE as f32);
            s.speed = s.speed.max(length(v));
            s.turn = s.turn.max((w[1].0[4] - w[0].0[4]).abs() * RATE as f32);
            if let Some(v0) = v0 {
                s.accel = s.accel.max(length(sub(v, v0)) * RATE as f32);
            }
            v0 = Some(v);
        }
        s
    }

    /// Whether a place is on the player's side of a closed room's walls (always, in a world that has none).
    fn reachable(&self, p: V) -> bool {
        match self.name {
            "open" => true,
            // The room's own inside: every simulated room but the open world is one or two boxes from its first solids.
            _ => {
                let (floor, ceiling) = (self.solids[0], self.solids[1]);
                let within = |f: &Solid| p[0] > f.lo[0] && p[0] < f.hi[0] && p[2] > f.lo[2] && p[2] < f.hi[2];
                let second = self.name == "rooms" && self.solids.iter().any(|s| s.hi[1] <= 0.0 && within(s));
                (within(&floor) || second) && p[1] > floor.hi[1] && p[1] < ceiling.lo[1]
            }
        }
    }

    /// The depth frames of a flight's poses: (seconds, index of the pose).
    pub fn depth_moments(poses: usize) -> Vec<(f32, usize)> {
        let frames = (poses as f32 / RATE as f32 * FRAMES) as usize;
        (0..frames).filter(|k| k % DEPTH_EVERY == DEPTH_EVERY - 1).map(|k| (k as f32 / FRAMES, (k as f32 / FRAMES * RATE as f32) as usize)).collect()
    }
}
