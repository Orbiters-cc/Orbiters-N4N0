//! Where the camera goes next: through free space joined to the player, to where it sees the most that is still unseen, in one smooth
//! flight.
//!
//! It is asked for a short piece at a time and plans each one from everything the map knows by then. Its speed and its turn carry
//! over from piece to piece, so the flight has no stops and no jerks, and neighbouring pictures overlap.

use crate::map::{sector, Kind, Map, VOXEL};
use crate::{along, axes, dot, length, place, sub, Pose, V};
use std::collections::VecDeque;

/// What a flight may do.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Its whole length, seconds.
    pub seconds: f32,
    /// How far from the player it goes sideways, and how far under and over their head, metres.
    pub reach: f32,
    pub heights: [f32; 2],
    /// Metres a second, and a second squared.
    pub speed: f32,
    pub accel: f32,
    /// Degrees a second, and a second squared.
    pub turn: f32,
    pub turn_accel: f32,
    /// Whether each goal's view is taken before the next one: slow flights leave places too early otherwise, fast ones see it on their way.
    pub whole_views: bool,
}

impl Limits {
    /// A 3D picture of a world that flies for `seconds`.
    pub fn picture(seconds: f32) -> Self {
        Self { seconds, reach: 12.0, heights: [-1.2, 3.0], speed: 9.0, accel: 45.0, turn: 450.0, turn_accel: 3600.0, whole_views: false }
    }

    /// A scan of at most `seconds`: slow enough for sharp frames and many keyframes.
    pub fn scan(seconds: f32) -> Self {
        Self { speed: 1.5, accel: 4.0, turn: 75.0, turn_accel: 300.0, whole_views: true, ..Self::picture(seconds) }
    }
}

/// How long a piece is, seconds: the next one is planned with what depth showed up to the end of this one.
pub const PIECE_S: f32 = 0.3;
// Most of the numbers below came from a search over simulated rooms made up from a number, checked on others it never saw
// (docs/world-map.md).
/// The gaze is chosen for where the camera will be this much later, or for the end of its way when that is nearer, seconds.
const AHEAD_S: f32 = 2.38;
/// What a new goal costs besides the way there, seconds.
const GOAL_S: f32 = 0.926;
/// The present goal stays when this share of what it still gives a second is more than any other goal gives.
const BETTER: f32 = 0.386;
/// How far a ray of a view looks, metres, and how much unseen space along it is worth as much as a whole new surface.
const LOOK_M: f32 = 8.0;
const UNSEEN_M: f32 = 0.211;
/// A view worth less than this shows little new: a whole new one is worth 5 or so.
const LEAST_GAIN: f32 = 1.2;
/// The nearer half of what a view is worth lies within this of the player, metres.
const HOME_M: f32 = 9.0;
/// A goal lies at least this far when there is one: what is seen from one place alone has no depth to a reconstruction.
const LEAST_WAY_M: f32 = 1.69;
/// A surface this far away fills its share of a view as it is worth: nearer it is a smaller piece of the place, farther a larger.
const PLAIN_M: f32 = 8.38;
/// At most this many times as much, and growing by this power of how far it is.
const LARGEST: f32 = 1.6;
const AREA_POWER: f32 = 1.23;
/// What a surface seen from no side yet, from one, two, three and more is worth another look, and what share of it is left when it was
/// seen from this very side.
const SIDES: [f32; 5] = [1.0, 0.291, 0.351, 0.142, 0.0096];
const SAME_SIDE: f32 = 0.121;
/// What an unknown place is worth that a picture on its way looks at.
const EXPECTED: f32 = 0.0898;
/// Turning half around for a view counts this much against it.
const TURNING: f32 = 0.49;
/// A view held for is still worth going on for at this share of what it was chosen for.
const STILL: f32 = 0.5;
/// How much harder than it speeds up it brakes for something in its way.
const BRAKE: f32 = 2.0;
/// In a world without depth nothing is known to be free but where the player stands: the camera goes around their head this near, metres,
/// its gaze turning this share of what it may, rising and sinking so many times a turn.
const RING_M: f32 = 0.3;
const RING_TURN: f32 = 0.4;
const RING_WAVES: f32 = 1.5;
/// A camera that started nearer than this to the player stands in the same open space, metres: about where one holds it.
const OWN_PLACE_M: f32 = 2.0;
/// How far from a tight place the way out of it may pass right beside things, metres.
const TIGHT_M: f32 = 1.2;
/// What the camera stands in is no thicker than this towards the player: a wall between them is not it, metres.
const WITHIN_M: f32 = 0.6;
/// Depth frames it takes to say a world writes none.
const BLIND_FRAMES: usize = 3;
/// Unseen space this far over the player's head is worth looking at as far as it is not the sky, metres.
const HIGH_M: f32 = 1.0;
/// A view from within this of where one was taken is the same view, metres, and worth this share of what it seems to be.
const TAKEN_M: f32 = 0.6;
const TAKEN: f32 = 0.2;
/// Half the picture's width and height, as tangents, at VRChat's usual zoom.
const TANGENTS: [f32; 2] = [0.777, 0.437];
/// Places weighed as the next goal at most.
const MOST_GOALS: usize = 350;
/// The views weighed at each place: every 30° around, at these pitches.
const YAWS: usize = 12;
const RAY_ELEVATIONS: [f32; 5] = [-50.0, -22.0, 0.0, 22.0, 50.0];
const PITCHES: [f32; 3] = [25.0, 0.0, -25.0];
/// The rays of [`RAY_ELEVATIONS`] each of [`PITCHES`] sees.
const PITCH_RAYS: [[usize; 2]; 3] = [[0, 3], [1, 4], [2, 5]];

const NONE: u32 = u32::MAX;

pub struct Explorer {
    pub map: Map,
    limits: Limits,
    rate: u32,
    /// The player's head: the middle of everything, and always inside.
    player: V,
    /// Where it started.
    start: V,
    at: V,
    velocity: V,
    yaw: f32,
    pitch: f32,
    roll: f32,
    yaw_rate: f32,
    pitch_rate: f32,
    flown: f32,
    goal: Option<V>,
    /// The view the goal is worth going to for: its pitch and yaw, and what it was worth.
    view: Option<(f32, f32, f32)>,
    /// The views taken already: from where, and which.
    taken: Vec<(V, usize, usize)>,
    /// The way to the goal, the nearest place first.
    way: Vec<V>,
    joined: bool,
    /// The way to the player was looked at once.
    asked: bool,
    /// On its way out of something it stands in.
    freeing: bool,
    over: bool,
    idle: usize,
    told_blind: bool,
    /// Whether this world writes no depth: judged once, by the opening look. A flight that has begun by the map goes on by it.
    blind: Option<bool>,
    /// Work space of [`Self::reach`].
    from: Vec<u32>,
    pub log: Vec<String>,
}

/// The places that can be reached, the nearest first, and how many steps away.
struct Reach {
    order: Vec<(u32, u16)>,
}

impl Explorer {
    /// A flight from `start` around the player whose head is at `player` (`None`: not known, the camera's own place stands for it).
    pub fn new(start: Pose, player: Option<V>, limits: Limits, rate: u32) -> Self {
        let at = place(&start);
        let head = player.unwrap_or(at);
        let mut map = Map::new(head);
        map.went(at, at);
        let n = map.len();
        Self {
            map,
            limits,
            rate,
            player: head,
            start: at,
            at,
            velocity: [0.0; 3],
            yaw: start[4],
            pitch: start[3],
            roll: start[5],
            yaw_rate: 0.0,
            pitch_rate: 0.0,
            flown: 0.0,
            goal: None,
            view: None,
            taken: Vec::new(),
            way: Vec::new(),
            joined: false,
            asked: false,
            freeing: false,
            over: false,
            idle: 0,
            told_blind: false,
            blind: None,
            from: vec![NONE; n],
            log: Vec::new(),
        }
    }

    pub fn pose(&self) -> Pose {
        [self.at[0], self.at[1], self.at[2], self.pitch, self.yaw, self.roll]
    }

    /// Seconds flown.
    pub fn flown(&self) -> f32 {
        self.flown
    }

    /// Whether this world writes no depth, by what came before the flight. The map leads nowhere then: a flight that needs none shows more of
    /// such a place than the ring around the player's head it falls back to.
    pub fn without_depth(&self) -> bool {
        self.map.frames >= BLIND_FRAMES && self.map.blind()
    }

    /// The next piece of the flight. `None`: the time is up, or little new is left to see.
    pub fn next(&mut self) -> Option<Vec<Pose>> {
        if self.over || self.flown + 0.5 / self.rate as f32 >= self.limits.seconds {
            return None;
        }
        if !self.joined {
            if let Some(poses) = self.join() {
                self.flown += poses.len() as f32 / self.rate as f32;
                self.shown(&poses);
                return Some(poses);
            }
        }
        if self.map.frames >= BLIND_FRAMES && self.blind.is_none() {
            self.blind = Some(self.map.blind());
        }
        if self.blind == Some(true) {
            return Some(self.ring(PIECE_S.min(self.limits.seconds - self.flown)));
        }
        let gain = self.choose();
        if gain < LEAST_GAIN {
            self.idle += 1;
            // Little to win because depth says little here is not a place seen: the time is used.
            let untold = self.idle >= 2 && self.untold();
            if untold && self.goal.is_none() && !self.map.solid_between(self.at, self.player) {
                return Some(self.ring(PIECE_S.min(self.limits.seconds - self.flown)));
            }
            if self.idle >= 2 && !untold {
                self.over = true;
                self.log.push(format!("{:.1} s flown: little new is left to see", self.flown)); // i18n: not shown
                return None;
            }
        } else {
            self.idle = 0;
        }
        Some(self.fly(PIECE_S.min(self.limits.seconds - self.flown)))
    }

    /// The camera and the player are in one place. When something solid stands between them and no way is known around it, the camera is on
    /// the outside: it goes in to the player, the one time it passes through a wall, and looks around there. When nobody has looked that
    /// way yet, it looks first.
    fn join(&mut self) -> Option<Vec<Pose>> {
        if length(sub(self.at, self.player)) < 2.0 * VOXEL {
            self.joined = true;
            return None;
        }
        let blocked = self.map.solid_between(self.at, self.player);
        let to = sub(self.player, self.at);
        if !blocked {
            let unknown = !self.map.all_free(self.at, self.player);
            if unknown && !self.asked {
                self.asked = true;
                let yaw = self.yaw + wrap(to[0].atan2(to[2]).to_degrees() - self.yaw);
                let n = ((wrap(yaw - self.yaw).abs() / self.limits.turn + 0.15) * self.rate as f32).ceil() as usize;
                let (from, tilt) = (self.yaw, self.pitch);
                let poses = (1..=n).map(|i| {
                    let t = ease(i as f32 / n as f32);
                    [self.at[0], self.at[1], self.at[2], tilt * (1.0 - t), from + (yaw - from) * t, self.roll]
                });
                let poses = poses.collect();
                (self.yaw, self.pitch) = (yaw, 0.0);
                return Some(poses);
            }
            self.joined = true;
            let (a, b) = (self.at, self.player);
            self.map.went(a, b);
            return None;
        }
        self.joined = true;
        let home = self.map.voxel(self.player);
        let reach = self.reach(self.at);
        let near = |v: [usize; 3]| home.is_some_and(|h| (0..3).all(|k| v[k].abs_diff(h[k]) <= 3));
        if reach.order.iter().any(|&(i, _)| near(self.unpack(i as usize))) {
            return None;
        }
        self.log.push("the camera stood outside of where the player is: it went in to them".into()); // i18n: not shown
        let (from, to) = (self.at, [self.player[0], self.player[1] + 0.1, self.player[2]]);
        let mut poses = Vec::new();
        let n = ((1.5 * length(sub(to, from)) / 8.0).max(0.1) * self.rate as f32).ceil() as usize;
        for i in 1..=n {
            let p = along(from, sub(to, from), ease(i as f32 / n as f32));
            poses.push([p[0], p[1], p[2], self.pitch, self.yaw, self.roll]);
        }
        let n = (0.8 * self.rate as f32) as usize;
        let (pitch, yaw) = (self.pitch, self.yaw);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            poses.push([to[0], to[1], to[2], pitch * (1.0 - ease(t)), yaw + 360.0 * ease(t), self.roll]);
        }
        (self.at, self.pitch, self.yaw) = (to, 0.0, yaw + 360.0);
        self.map.went(to, self.player);
        Some(poses)
    }

    /// Whether a third or more of what lies around the player is still unknown: depth said nothing of it.
    fn untold(&self) -> bool {
        let untold = |y: usize, elevation: f32| {
            let (sy, cy) = (y as f32 * std::f32::consts::TAU / YAWS as f32).sin_cos();
            let (se, ce) = elevation.to_radians().sin_cos();
            let mut along_it = (1..(LOOK_M / VOXEL) as usize).map(|s| self.map.at(along(self.player, [sy * ce, se, cy * ce], s as f32 * VOXEL)));
            along_it.find(|k| *k != Kind::Free) == Some(Kind::Unknown)
        };
        let unknown = (0..YAWS).flat_map(|y| RAY_ELEVATIONS.map(|e| (y, e))).filter(|(y, e)| untold(*y, *e)).count();
        3 * unknown > YAWS * RAY_ELEVATIONS.len()
    }

    fn unpack(&self, i: usize) -> [usize; 3] {
        let [_, dy, dz] = self.map.dims();
        [i / (dy * dz), i % dy, i / dy % dz]
    }

    /// Every place the camera can get to from `at`.
    fn reach(&mut self, at: V) -> Reach {
        self.from.fill(NONE);
        let mut order = Vec::new();
        let Some((first, tight)) = self.standing(at) else { return Reach { order } };
        let [_, dy, dz] = self.map.dims();
        let (px, py, pz) = (self.player[0], self.player[1], self.player[2]);
        let mut queue = VecDeque::new();
        let i = self.map.index(first);
        self.from[i] = i as u32;
        queue.push_back((i as u32, 0u16));
        while let Some((i, steps)) = queue.pop_front() {
            order.push((i, steps));
            let v = self.unpack(i as usize);
            for (k, step) in [(1usize, 1isize), (1, -1), (2, dy as isize), (2, -(dy as isize)), (0, (dy * dz) as isize), (0, -((dy * dz) as isize))] {
                let mut n = v;
                n[k] = n[k].wrapping_add_signed(step.signum());
                if n[k] >= self.map.dims()[k] {
                    continue;
                }
                let j = i.wrapping_add_signed(step as i32) as usize;
                if self.from[j] != NONE {
                    continue;
                }
                let c = self.map.centre(n);
                // Out of a tight place by whatever is free.
                if !self.map.clear(n) && !(tight && self.map.kind(j) == Kind::Free && length(sub(c, at)) < TIGHT_M) {
                    continue;
                }
                if (c[0] - px).powi(2) + (c[2] - pz).powi(2) > self.limits.reach.powi(2)
                    || c[1] < py + self.limits.heights[0]
                    || c[1] > py + self.limits.heights[1]
                {
                    continue;
                }
                self.from[j] = i;
                queue.push_back((j as u32, steps + 1));
            }
        }
        Reach { order }
    }

    /// The nearest voxel to `at` a camera can be in, within a metre and with nothing solid before it. With none, something is right beside
    /// the camera (somebody's sleeve, the edge of a panel): its own voxel, and that the place is a tight one.
    fn standing(&self, at: V) -> Option<([usize; 3], bool)> {
        let v = self.map.voxel(at)?;
        if self.map.clear(v) {
            return Some((v, false));
        }
        let mut best: Option<(f32, [usize; 3])> = None;
        for dx in -5i32..=5 {
            for dy in -5i32..=5 {
                for dz in -5i32..=5 {
                    let n = [v[0].wrapping_add_signed(dx as isize), v[1].wrapping_add_signed(dy as isize), v[2].wrapping_add_signed(dz as isize)];
                    if (0..3).any(|k| n[k] >= self.map.dims()[k]) || !self.map.clear(n) {
                        continue;
                    }
                    let c = self.map.centre(n);
                    let d = length(sub(c, at));
                    if best.is_none_or(|(b, _)| d < b) && !self.map.solid_between(at, c) {
                        best = Some((d, n));
                    }
                }
            }
        }
        best.map(|(_, n)| (n, false)).or(Some((v, true)))
    }

    /// What one ray from `at` would show that is not known yet.
    fn ray(&self, at: V, d: V) -> f32 {
        let (mut t, mut unseen, mut value) = (VOXEL, 0.0, 0.0);
        let high = self.player[1] + HIGH_M;
        while t < LOOK_M {
            let p = along(at, d, t);
            let Some(v) = self.map.voxel(p) else { break };
            let i = self.map.index(v);
            match self.map.kind(i) {
                Kind::Free => {}
                Kind::Unknown => {
                    let worth = if self.map.tried(i) {
                        0.05
                    } else if self.map.expected(i) {
                        EXPECTED
                    } else {
                        1.0
                    };
                    let worth = if p[1] > high { worth * (1.0 - self.map.sky()) } else { worth };
                    value += worth * VOXEL / UNSEEN_M * self.worth(p) * area(t);
                    unseen += VOXEL;
                    if unseen >= UNSEEN_M {
                        break;
                    }
                }
                Kind::Solid => {
                    // Seen from few sides, and not from this one: another view of it holds it together.
                    let sides = self.map.sides(i);
                    let new = SIDES[(sides.count_ones() as usize).min(4)];
                    let same = if sides & (1 << sector(p, at)) != 0 { SAME_SIDE } else { 1.0 };
                    value += new * same * self.worth(p) * area(t);
                    break;
                }
            }
            t += VOXEL;
        }
        value
    }

    /// What is near the player counts for more: a far room is never seen at their expense.
    fn worth(&self, p: V) -> f32 {
        let d = (p[0] - self.player[0]).powi(2) + (p[2] - self.player[2]).powi(2);
        1.0 / (1.0 + d / (HOME_M * HOME_M))
    }

    /// What each view from `at` is worth, by yaw and pitch.
    fn views(&self, at: V) -> [[f32; PITCHES.len()]; YAWS] {
        let mut rays = [[0.0f32; RAY_ELEVATIONS.len()]; YAWS];
        for (y, row) in rays.iter_mut().enumerate() {
            let (sy, cy) = (y as f32 * std::f32::consts::TAU / YAWS as f32).sin_cos();
            for (ray, elevation) in row.iter_mut().zip(RAY_ELEVATIONS) {
                let (se, ce) = elevation.to_radians().sin_cos();
                *ray = self.ray(at, [sy * ce, se, cy * ce]);
            }
        }
        let mut views: [[f32; PITCHES.len()]; YAWS] = std::array::from_fn(|y| {
            std::array::from_fn(|p| {
                let [from, to] = PITCH_RAYS[p];
                [YAWS - 1, 0, 1].iter().map(|side| rays[(y + side) % YAWS][from..to].iter().sum::<f32>()).sum()
            })
        });
        // Whatever the map still misses of a view that was taken, the same picture again will not show it.
        for (_, y, p) in self.taken.iter().filter(|(from, _, _)| length(sub(*from, at)) < TAKEN_M) {
            views[*y][*p] *= TAKEN;
            views[(y + 1) % YAWS][*p] *= TAKEN.sqrt();
            views[(y + YAWS - 1) % YAWS][*p] *= TAKEN.sqrt();
        }
        views
    }

    /// What the best view from `at` is worth.
    fn most(&self, at: V) -> f32 {
        self.views(at).iter().flatten().fold(0.0f32, |m, v| m.max(*v))
    }

    /// Sets the goal and the way to it. Returns what the best view from anywhere in reach is worth.
    fn choose(&mut self) -> f32 {
        // Something is right where the camera is: over to where the player stands, the one place that is free for certain.
        let to = sub(self.player, self.at);
        let away = length(to);
        self.freeing = self.map.at(self.at) == Kind::Solid
            && (0.5 * VOXEL..OWN_PLACE_M).contains(&away)
            && !self.map.solid_between(along(self.at, to, (WITHIN_M / away).min(1.0)), self.player);
        if self.freeing {
            (self.goal, self.view) = (None, None);
            self.way = vec![self.player];
            return f32::INFINITY;
        }
        let reach = self.reach(self.at);
        if reach.order.is_empty() {
            self.goal = None;
            self.way.clear();
            return self.best_view(self.at).0;
        }
        // One place in every metre or so, evenly over all of them when they are many.
        let spread: Vec<(u32, u16)> = reach.order.iter().copied().filter(|&(i, _)| self.unpack(i as usize).iter().all(|c| c % 4 == 1)).collect();
        let every = spread.len().div_ceil(MOST_GOALS).max(1);
        let left = self.limits.seconds - self.flown;
        // The best goal, and the best of those far enough.
        let mut best = (0.0f32, 0.0f32, None);
        let mut best_far = best;
        let mut most = self.best_view(self.at).0;
        for &(i, steps) in spread.iter().step_by(every).chain(std::iter::once(&reach.order[0])) {
            // Steps go along the axes: straight ways are up to 1.7 times shorter.
            let travel = 0.8 * f32::from(steps) * VOXEL / self.limits.speed;
            if travel > left {
                break;
            }
            let c = self.map.centre(self.unpack(i as usize));
            let value = self.most(c);
            let rate = value / (travel + GOAL_S);
            most = most.max(value);
            if rate > best.0 {
                best = (rate, value, Some(i));
            }
            if rate > best_far.0 && length(sub(c, self.at)) >= LEAST_WAY_M {
                best_far = (rate, value, Some(i));
            }
        }
        if best_far.0 > 0.3 * best.0 {
            best = best_far;
        }
        // A goal stays until its view is taken: left on arrival, before the gaze has come round, it would be chosen again and again.
        let held = self.goal.zip(self.view).and_then(|(goal, (pitch, yaw, worth))| {
            let i = self.map.voxel(goal).map(|v| self.map.index(v)).filter(|&i| self.from[i] != NONE)?;
            let there = length(sub(goal, self.at)) < 0.4 && wrap(yaw - self.yaw).abs() < 12.0 && (pitch - self.pitch).abs() < 10.0;
            let row = (yaw.rem_euclid(360.0) / 360.0 * YAWS as f32).round() as usize % YAWS;
            let tilt = PITCHES.iter().position(|p| *p == pitch)?;
            if there {
                self.taken.push((goal, row, tilt));
            }
            (!there && self.views(goal)[row][tilt] > STILL * worth && self.limits.whole_views).then_some(i)
        });
        if let Some(i) = held {
            best.2 = Some(i as u32);
        } else if let Some(goal) = self.goal {
            let kept = self.map.voxel(goal).map(|v| self.map.index(v)).filter(|&i| self.from[i] != NONE);
            if let Some(i) = kept.filter(|_| length(sub(goal, self.at)) > 0.5) {
                let rate = self.most(goal) / (length(sub(goal, self.at)) / self.limits.speed + GOAL_S);
                if rate * BETTER > best.0 {
                    best.2 = Some(i as u32);
                }
            }
        }
        self.way.clear();
        self.goal = None;
        if let Some(mut i) = best.2 {
            let goal = self.map.centre(self.unpack(i as usize));
            self.goal = Some(goal);
            if held.is_none() {
                self.view = Some(self.best_view(goal)).map(|(worth, pitch, yaw)| (pitch, yaw, worth));
            }
            loop {
                self.way.push(self.map.centre(self.unpack(i as usize)));
                let from = self.from[i as usize];
                if from == i {
                    break;
                }
                i = from;
            }
            self.way.reverse();
        }
        most
    }

    /// The best view from `at`: its worth, pitch and yaw, turning far counting against it.
    fn best_view(&self, at: V) -> (f32, f32, f32) {
        let views = self.views(at);
        let mut best = (f32::MIN, 0.0, self.pitch, self.yaw);
        for (y, row) in views.iter().enumerate() {
            let yaw = y as f32 * 360.0 / YAWS as f32;
            let turn = wrap(yaw - self.yaw);
            for (value, pitch) in row.iter().zip(PITCHES) {
                // Going on the way it turns already costs less than turning back.
                let against = if turn * self.yaw_rate < 0.0 { 0.15 } else { 0.0 };
                let score = value * (1.0 - TURNING * turn.abs() / 180.0 - 0.1 * (pitch - self.pitch).abs() / 50.0 - against);
                if score > best.0 {
                    best = (score, *value, pitch, self.yaw + turn);
                }
            }
        }
        (best.1, best.2, best.3)
    }

    /// Flies the way for `seconds`.
    fn fly(&mut self, seconds: f32) -> Vec<Pose> {
        let dt = 1.0 / self.rate as f32;
        let n = ((seconds * self.rate as f32).round() as usize).max(1);
        let ahead = self.ahead(self.at, AHEAD_S * self.limits.speed);
        let (_, mut pitch, mut yaw) = self.best_view(ahead);
        // In time for the goal's own view.
        if let (Some((p, y, _)), true) = (self.view, self.limits.whole_views) {
            let mut left = 0.0;
            let mut from = self.at;
            for p in &self.way {
                left += length(sub(*p, from));
                from = *p;
            }
            let turn = wrap(y - self.yaw);
            if left / self.limits.speed <= turn.abs() / self.limits.turn + PIECE_S {
                (pitch, yaw) = (p, self.yaw + turn);
            }
        }
        let mut poses = Vec::with_capacity(n);
        for i in 0..n {
            if i % 6 == 0 {
                self.trim();
            }
            // Towards the farthest place of the way in a straight line from here, as fast as still lets it stop at the end.
            let wanted = match self.way.first() {
                Some(next) => {
                    let to = sub(*next, self.at);
                    let left = length(to) + self.way.windows(2).map(|w| length(sub(w[1], w[0]))).sum::<f32>();
                    let l = length(to).max(1e-4);
                    // Slow enough at the next bend to take it.
                    let bend = self.way.get(1).map_or(1.0, |after| {
                        let on = sub(*after, *next);
                        (dot(to, on) / (l * length(on).max(1e-4))).max(0.0)
                    });
                    let through = self.limits.speed * (0.12 + 0.88 * bend * bend);
                    let speed = self
                        .limits
                        .speed
                        .min((1.6 * self.limits.accel * left).sqrt())
                        .min(left * 8.0)
                        .min((through * through + 1.4 * self.limits.accel * l).sqrt());
                    to.map(|v| v / l * speed)
                }
                None => [0.0; 3],
            };
            // What it flies towards now, the way or not, it can still brake for.
            let going = length(self.velocity);
            let mut accel = self.limits.accel;
            let mut wanted = wanted;
            if let Some(room) = self.room(going) {
                let most = (1.4 * BRAKE * self.limits.accel * room).sqrt();
                if dot(wanted, self.velocity) / going > most {
                    wanted = self.velocity.map(|v| v / going * most);
                    accel *= BRAKE;
                }
            }
            let change = sub(wanted, self.velocity);
            let most = accel * dt;
            let share = (most / length(change).max(1e-6)).min(1.0);
            self.velocity = along(self.velocity, change, share);
            let next = along(self.at, self.velocity, dt);
            // Beside a wall is where it stops in when that shows up late, and comes back from.
            if self.freeing || self.map.at(next) == Kind::Free || (self.map.at(self.at) != Kind::Free && self.map.at(next) != Kind::Solid) {
                self.at = next;
            } else {
                // Along what is in the way, never into it.
                let mut moved = false;
                for k in 0..3 {
                    let mut p = self.at;
                    p[k] = next[k];
                    if self.map.at(p) == Kind::Free {
                        self.at = p;
                        moved = true;
                    } else {
                        self.velocity[k] = 0.0;
                    }
                }
                if !moved {
                    self.velocity = [0.0; 3];
                }
            }
            (self.yaw, self.yaw_rate) = turned(self.yaw, self.yaw_rate, yaw, self.limits.turn, self.limits.turn_accel, dt);
            (self.pitch, self.pitch_rate) = turned(self.pitch, self.pitch_rate, pitch, self.limits.turn * 0.5, self.limits.turn_accel * 0.5, dt);
            poses.push(self.pose());
        }
        self.flown += n as f32 * dt;
        self.shown(&poses);
        poses
    }

    /// How far it can go on as it flies now, where that is less than it may need to stop.
    fn room(&self, speed: f32) -> Option<f32> {
        if speed < 0.2 || !self.map.clear_at(self.at) {
            return None;
        }
        let needs = speed * speed / (1.4 * BRAKE * self.limits.accel) + 0.5 * VOXEL;
        let steps = (needs / (0.25 * VOXEL)).ceil() as usize;
        (1..=steps).map(|s| s as f32 * 0.25 * VOXEL).find(|t| !self.map.clear_at(along(self.at, self.velocity, t / speed))).map(|t| (t - 0.25 * VOXEL).max(0.0))
    }

    /// Around the player's head and over to where the camera stood, looking out: all there is to do where nothing is known.
    fn ring(&mut self, seconds: f32) -> Vec<Pose> {
        if !self.told_blind {
            self.told_blind = true;
            self.log.push("no depth in this world: around the player only".into()); // i18n: not shown
            // i18n: not shown
        }
        let dt = 1.0 / self.rate as f32;
        let n = ((seconds * self.rate as f32).round() as usize).max(1);
        let away = length(sub(self.start, self.player));
        let poses: Vec<Pose> = (0..n)
            .map(|_| {
                (self.yaw, self.yaw_rate) = turned(self.yaw, self.yaw_rate, self.yaw + 360.0, self.limits.turn * RING_TURN, self.limits.turn_accel, dt);
                let (sy, cy) = self.yaw.to_radians().sin_cos();
                let wave = (self.yaw * RING_WAVES).to_radians().sin();
                (self.pitch, self.pitch_rate) = turned(self.pitch, self.pitch_rate, 22.0 * wave, self.limits.turn * 0.5, self.limits.turn_accel * 0.5, dt);
                self.flown += dt;
                // Once over to where it stood itself and back: the other place known to be free, and another side of everything.
                let over = if away < OWN_PLACE_M { (std::f32::consts::PI * self.flown / self.limits.seconds).sin().powi(2) } else { 0.0 };
                let ring = RING_M * (1.0 - over);
                let middle = along(self.player, sub(self.start, self.player), over);
                let to = [middle[0] + ring * sy, middle[1] + 0.2 * wave * (1.0 - over), middle[2] + ring * cy];
                let wanted = sub(to, self.at).map(|v| v * 6.0);
                let wanted = wanted.map(|v| v * (self.limits.speed / length(wanted).max(1e-6)).min(1.0));
                let change = sub(wanted, self.velocity);
                self.velocity = along(self.velocity, change, (self.limits.accel * dt / length(change).max(1e-6)).min(1.0));
                self.at = along(self.at, self.velocity, dt);
                self.pose()
            })
            .collect();
        poses
    }

    /// The pictures these poses give are as good as taken.
    fn shown(&mut self, poses: &[Pose]) {
        for p in poses.iter().step_by((0.07 * self.rate as f32) as usize + 1) {
            self.map.looks(axes(p), place(p), TANGENTS);
        }
    }

    /// Leaves out of the way what the camera need not go through any more.
    fn trim(&mut self) {
        let mut keep = 0;
        for (i, p) in self.way.iter().enumerate().skip(1).take(40) {
            if self.map.line_clear(self.at, *p) {
                keep = i;
            } else if i > keep + 12 {
                break;
            }
        }
        self.way.drain(..keep);
    }

    /// The place `metres` farther along the way.
    fn ahead(&self, at: V, metres: f32) -> V {
        let (mut from, mut left) = (at, metres);
        for p in &self.way {
            let d = length(sub(*p, from));
            if d >= left {
                return along(from, sub(*p, from), left / d.max(1e-4));
            }
            left -= d;
            from = *p;
        }
        from
    }
}

/// How large a piece of the place a ray stands for that ends `t` metres away.
fn area(t: f32) -> f32 {
    (t / PLAIN_M).powf(AREA_POWER).clamp(0.05, LARGEST)
}

fn ease(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn wrap(a: f32) -> f32 {
    (a + 180.0).rem_euclid(360.0) - 180.0
}

/// An angle and its rate a moment later, on the way to `to` without passing it, within a rate and how fast the rate may change.
fn turned(at: f32, rate: f32, to: f32, most: f32, accel: f32, dt: f32) -> (f32, f32) {
    let left = to - at;
    let wanted = (left * 8.0).clamp(-most, most);
    let wanted = wanted.signum() * wanted.abs().min((1.6 * accel * left.abs()).sqrt());
    let rate = rate + (wanted - rate).clamp(-accel * dt, accel * dt);
    (at + rate * dt, rate)
}
