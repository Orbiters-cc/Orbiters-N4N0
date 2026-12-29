//! Which tracker is on which part of the body, where nobody has said. The common sense of it: the headset is the head and is above
//! all; the waist is under it, never a metre away; two trackers under one are the feet under the waist; a tracker on a foot is 3 to
//! 10 cm above the ground when that stands; left and right are where they are. (The feet's metre is over the ground: a tall
//! person's are farther than that below their head.) What lies on a desk while the person moves is on nobody.
use super::Role;
use crate::anim::smooth;
use glam::{Vec2, Vec3};

pub const ROLES: [Role; 8] = [Role::Waist, Role::Chest, Role::FootL, Role::FootR, Role::KneeL, Role::KneeR, Role::ElbowL, Role::ElbowR];
pub const N: usize = ROLES.len();
/// A tracker that costs this much where it fits best is on nobody.
pub const NOBODY: f32 = 9.0;

pub fn index(r: Role) -> Option<usize> {
    ROLES.iter().position(|x| *x == r)
}

/// The person as far as the headset and controllers tell.
#[derive(Clone, Copy, Debug)]
pub struct Someone {
    /// Eyes above the ground when they stand straight.
    pub eyes: f32,
    /// Under the neck, over the ground.
    pub middle: Vec2,
    /// Which way they face, radians.
    pub yaw: f32,
    /// How high the head is against standing straight, 0 to 1.
    pub up: f32,
    /// The middles of the upper arms.
    pub arms: [Vec3; 2],
}

/// What it costs to say that a tracker there is on each part. 0 is right where it is usual, 1 is a usual distance from that.
pub fn costs(p: Vec3, s: &Someone) -> [f32; N] {
    let from = Vec2::new(p.x, p.z) - s.middle;
    let (ahead, right) = (Vec2::new(s.yaw.sin(), s.yaw.cos()), Vec2::new(s.yaw.cos(), -s.yaw.sin()));
    let (fwd, side) = (from.dot(ahead), from.dot(right));
    let far = from.length();
    let k = s.eyes / 1.6;
    // Whoever is not upright has hips and chest lower, and all of it less surely where it is.
    let (low, loose) = ((s.up - 0.55).max(0.0) / 0.45, 1.0 + 1.5 * (1.0 - s.up).clamp(0.0, 1.0));
    let sq = |x: f32, of: f32| (x / (of * k * loose)).powi(2);
    let waist = 0.62 - 0.40 * (1.0 - low.min(1.0));
    let chest = s.up - 0.21;
    let mut out = [f32::INFINITY; N];
    // Never a metre from the head, over the ground; the waist not by any way.
    if far > 1.0 * k.max(1.0) {
        return out;
    }
    let head = Vec3::new(s.middle.x, s.up * s.eyes, s.middle.y);
    if p.distance(head) < 1.0 * k.max(1.0) && p.y < head.y - 0.2 * k {
        out[0] = sq(p.y - waist * s.eyes, 0.11) + sq(far, 0.16);
        out[1] = 0.3 + sq(p.y - chest * s.eyes, 0.08) + sq(side, 0.08) + sq(fwd, 0.17);
    }
    for i in 0..2 {
        let sg = if i == 0 { -1.0 } else { 1.0 };
        // 3 to 10 cm above the ground, one that is lifted more.
        let off = (p.y - 0.10).max(0.03 - p.y).max(0.0);
        out[2 + i] = sq(off, 0.10) + sq(side - sg * 0.12, 0.20) + sq(fwd, 0.30);
        out[4 + i] = 0.6 + sq(p.y - 0.37 * s.eyes, 0.09) + sq(side - sg * 0.12, 0.13) + sq(fwd - 0.05, 0.22);
        let a = s.arms[i];
        out[6 + i] = 0.6 + sq(p.distance(a), 0.12);
    }
    out
}

/// The same as the person calibrates: they stand as the avatar does, and where a tracker is decides. What SteamVR's roles say of it is a hint, no more
/// (two trackers with one role between them, or yesterday's roles, left a foot without its own); and what it stayed behind of is not on them.
pub fn costs_now(p: Vec3, s: &Someone, said: Option<Role>, alive: &Alive) -> [f32; N] {
    let mut c = costs(p, s);
    let hint = said.map(index);
    for (r, c) in c.iter_mut().enumerate() {
        *c += match hint {
            None => 0.0,
            Some(Some(said)) if said == r => -0.6,
            Some(Some(_)) => 0.6,
            // (A camera, a keyboard: still a foot's where one is, and held before a belly it is nobody's.)
            Some(None) if (2..6).contains(&r) => 1.5,
            Some(None) => NOBODY,
        };
        *c += NOBODY * alive.lies(true, true);
        // (More than a hand's length from the arm it is on nobody's arm: they stand still for this.)
        if r >= 6 && *c > 4.0 {
            *c = f32::INFINITY;
        }
    }
    c
}

/// The cheapest way to say who is who, every part once: for each tracker its part, and what all of it costs. A tracker on nobody
/// costs [`NOBODY`].
pub fn assign(c: &[[f32; N]]) -> (Vec<Option<usize>>, f32) {
    const SETS: usize = 1 << N;
    let mut best = vec![f32::INFINITY; SETS];
    best[0] = 0.0;
    let mut chose: Vec<[u8; SETS]> = vec![[255; SETS]; c.len()];
    for (t, c) in c.iter().enumerate() {
        let mut next = vec![f32::INFINITY; SETS];
        for set in 0..SETS {
            if !best[set].is_finite() {
                continue;
            }
            let none = best[set] + NOBODY;
            if none < next[set] {
                (next[set], chose[t][set]) = (none, 255);
            }
            for (r, cost) in c.iter().enumerate().filter(|(r, c)| set & (1 << r) == 0 && **c < NOBODY * 1.5) {
                let to = set | (1 << r);
                if best[set] + cost < next[to] {
                    (next[to], chose[t][to]) = (best[set] + cost, r as u8);
                }
            }
        }
        best = next;
    }
    // Nobody wears one tracker on a foot, or some on the knees and none on the waist, where it could be told otherwise.
    let odd = |set: usize| {
        let on = |r: usize| set & (1 << r) != 0;
        let mut odd = 0.0;
        if on(2) != on(3) {
            odd += 3.0;
        }
        if !on(0) {
            odd += (1..N).filter(|r| on(*r) && !(2..4).contains(r)).count() as f32 * 1.5;
        }
        if on(4) != on(5) {
            odd += 0.5;
        }
        odd
    };
    let mut set = (0..SETS).min_by(|a, b| (best[*a] + odd(*a)).total_cmp(&(best[*b] + odd(*b)))).unwrap_or(0);
    let all = best[set] + odd(set);
    let mut out = vec![None; c.len()];
    for t in (0..c.len()).rev() {
        let r = chose[t][set];
        if r != 255 {
            out[t] = Some(r as usize);
            set &= !(1 << r);
        }
    }
    (out, all)
}

/// Whether something moves as a body does or lies where it was put.
#[derive(Clone, Copy, Debug, Default)]
pub struct Alive {
    begun: bool,
    slow: Vec3,
    /// Since it moved more than its own noise.
    pub still: f32,
    /// How far the person's head has gone since then.
    head: Vec3,
    pub left: f32,
    /// It has moved at all.
    pub moved: bool,
}

impl Alive {
    pub fn see(&mut self, p: Vec3, head: Vec3, dt: f32) {
        if !self.begun {
            *self = Self { begun: true, slow: p, head, ..Self::default() };
        }
        self.slow += (p - self.slow) * (1.0 - (-dt / 1.5).exp());
        if p.distance(self.slow) > 0.0022 {
            (self.still, self.left, self.head) = (0.0, 0.0, head);
            self.moved = true;
        } else {
            self.still += dt;
            self.left = self.left.max(Vec2::new(head.x - self.head.x, head.z - self.head.z).length());
        }
    }
    /// 0 it may be on them, 1 it is not: they went, or moved, and it stayed. `known`: it is taken for a part of them, or SteamVR says so.
    pub fn lies(&self, foot: bool, known: bool) -> f32 {
        // A foot stands still while the rest moves, but no farther than a step. So do the hips of somebody who sits and bends: what
        // has moved with them is not left behind for as little as what has lain there from the start.
        let rests = foot || (known && self.moved);
        let far = if rests { 0.55 } else { 0.06 };
        let long = if rests { 2.0 } else { 0.7 };
        smooth((self.left - far) / (0.4 * far)) * smooth((self.still - long) / 0.3)
    }
}
