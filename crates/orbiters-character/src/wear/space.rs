//! A tracking system that is not the headset's, roughly lined up with it: a turn about the vertical and a shift, for both know which
//! way is down. Told first from how a body stands (feet on the ground, waist under the head, both facing as it does), then from how
//! it moves: waist and head walk and turn together. Where the two agree already, nothing is changed. (The driver's line-up,
//! `orbiters-smooth`, is the exact one.)
use super::{LinedBy, Pose};
use super::solve::wrap;
use super::who::{self, N, NOBODY, Someone};
use crate::anim::smooth;
use glam::{Mat3, Quat, Vec2, Vec3};
use std::collections::VecDeque;

/// A turn about the vertical, then a shift.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Space {
    pub yaw: f32,
    pub shift: Vec3,
}
impl Space {
    pub const SAME: Self = Self { yaw: 0.0, shift: Vec3::ZERO };
    pub fn pose(self) -> Pose {
        Pose::new(self.shift, Quat::from_rotation_y(self.yaw))
    }
    pub fn at(self, p: Vec3) -> Vec3 {
        Quat::from_rotation_y(self.yaw) * p + self.shift
    }
    /// Turned by `yaw`, with this place of its own there in the room.
    fn over(yaw: f32, own: Vec3, room: Vec3) -> Self {
        Self { yaw, shift: room - Quat::from_rotation_y(yaw) * own }
    }
}

/// How surely the two are lined up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Told {
    /// By how they stand only: ahead and behind may be mistaken.
    Standing,
    /// By how they sway.
    Swaying,
    /// By how they walk and turn.
    Moving,
}

const UNKNOWN: usize = 7;

/// Its trackers are hidden to go somewhere else at once no more often than this, seconds: in between it only glides.
const HOPS_EVERY: f32 = 4.0;

/// So far from where it was told, metres, a turn that is some degrees off has the trackers somewhere else: 3 degrees are 1.4 m after 26 m by the
/// stick (2026-12-30). There it says how the space is turned, and no longer where it is.
const NEAR: f32 = 2.5;

/// How far somebody leans, sits low or lies, 0 to 1: so much farther from under their head their hips and feet may be. (The hips of somebody who
/// leans back in a chair are 80 cm from there, and their feet 1.3 m: 2026-12-30.)
fn stretched(s: &Someone) -> f32 {
    smooth((0.92 - s.up) / 0.25)
}

/// Where the space may be is asked again after so long while nobody knows, and once it is known, seconds: every way its trackers could be on a body
/// is tried, and in between nobody has moved much.
const UNSURE: f32 = 0.1;
const SURE: f32 = 0.2;

/// Fits a waist to the place under the head, over all that was seen: how its space is turned and shifted, and where the body's
/// middle is on the tracker.
#[derive(Clone, Debug)]
struct Fit {
    a: [[f64; UNKNOWN]; UNKNOWN],
    b: [f64; UNKNOWN],
    last: Option<(Vec2, Quat)>,
    since: f32,
}
impl Default for Fit {
    fn default() -> Self {
        Self { a: [[0.0; UNKNOWN]; UNKNOWN], b: [0.0; UNKNOWN], last: None, since: 0.0 }
    }
}
struct Fitted {
    yaw: f32,
    /// How far off that may be, radians.
    within: f32,
    /// On the tracker, in its own axes: the body's middle.
    middle: Vec3,
    middle_within: f32,
    /// How surely, each way on the tracker.
    middle_spread: Mat3,
    shift: Vec2,
    whole: f32,
}

impl Fitted {
    /// How far off the body's middle may be over the ground, the tracker held so, metres. Whoever walks straight on tells which way the space
    /// is turned, and not whether the tracker is on their belly or their back: that takes a turn of theirs.
    fn beside(&self, turn: Quat) -> f32 {
        let up = turn.inverse() * Vec3::Y;
        let c = self.middle_spread;
        (c.x_axis.x + c.y_axis.y + c.z_axis.z - up.dot(c * up)).max(0.0).sqrt()
    }
}

impl Fit {
    /// The tracker in its own space, and the place under the head in the room. Whether that said anything.
    fn see(&mut self, t: &Pose, under: Vec2, dt: f32) -> bool {
        self.since += dt;
        let moved = self.last.is_none_or(|(p, q)| p.distance(under) > 0.05 || q.angle_between(t.turn) > 0.17);
        if !moved && self.since < 1.0 {
            return false;
        }
        let weigh = if moved { 1.0 } else { 0.15 };
        (self.last, self.since) = (Some((under, t.turn)), 0.0);
        // What was seen long ago counts less: a tracker slips.
        let keep = if moved { 0.997 } else { 1.0 };
        self.a.iter_mut().flatten().for_each(|v| *v *= keep);
        self.b.iter_mut().for_each(|v| *v *= keep);
        // The room turned back into its space (cos, sin), less the shift, less the middle on the tracker, is where the tracker is.
        let (x, y, z) = (t.turn * Vec3::X, t.turn * Vec3::Y, t.turn * Vec3::Z);
        let rows = [
            ([under.x, -under.y, -1.0, 0.0, -x.x, -y.x, -z.x], t.at.x),
            ([under.y, under.x, 0.0, -1.0, -x.z, -y.z, -z.z], t.at.z),
        ];
        for (r, to) in rows {
            for i in 0..UNKNOWN {
                for k in 0..UNKNOWN {
                    self.a[i][k] += f64::from(weigh * r[i] * r[k]);
                }
                self.b[i] += f64::from(weigh * r[i] * to);
            }
        }
        true
    }

    fn solve(&self, same: bool) -> Option<Fitted> {
        /// How far the hips are from under the head, standing and walking about; and how far off the hips' middle a tracker sits.
        const OFF: f64 = 0.05;
        const SITS: f64 = 0.15;
        let mut a = self.a;
        let mut b = self.b;
        for i in 4..7 {
            a[i][i] += (OFF / SITS).powi(2);
        }
        if same {
            // Its space is known: only the tracker's own middle is asked for.
            for (i, v) in [1.0, 0.0, 0.0, 0.0].into_iter().enumerate() {
                a[i][i] += 1e6;
                b[i] += 1e6 * v;
            }
        } else {
            for r in a.iter_mut().enumerate() {
                r.1[r.0] += 1e-6;
            }
        }
        let inv = inverse(a)?;
        let x: Vec<f64> = inv.iter().map(|r| r.iter().zip(&b).map(|(a, b)| a * b).sum()).collect();
        let whole = x[0].hypot(x[1]);
        let within = (OFF * (inv[0][0] + inv[1][1]).sqrt()) as f32;
        let mid = (OFF * (inv[4][4] + inv[5][5] + inv[6][6]).sqrt()) as f32;
        let yaw = x[1].atan2(x[0]) as f32;
        let own = Vec3::new(x[2] as f32, 0.0, x[3] as f32);
        let back = Quat::from_rotation_y(yaw) * own;
        Some(Fitted {
            yaw,
            within,
            middle: Vec3::new(x[4] as f32, x[5] as f32, x[6] as f32),
            middle_within: mid,
            middle_spread: Mat3::from_cols_array_2d(&[0, 1, 2].map(|i| [0, 1, 2].map(|k| (OFF * OFF * inv[4 + i][4 + k]) as f32))),
            shift: Vec2::new(back.x, back.z),
            whole: whole as f32,
        })
    }
}

fn inverse(mut a: [[f64; UNKNOWN]; UNKNOWN]) -> Option<[[f64; UNKNOWN]; UNKNOWN]> {
    let mut inv = [[0.0; UNKNOWN]; UNKNOWN];
    (0..UNKNOWN).for_each(|i| inv[i][i] = 1.0);
    for i in 0..UNKNOWN {
        let p = (i..UNKNOWN).max_by(|x, y| a[*x][i].abs().total_cmp(&a[*y][i].abs()))?;
        if a[p][i].abs() < 1e-12 {
            return None;
        }
        (a.swap(i, p), inv.swap(i, p));
        let d = a[i][i];
        (0..UNKNOWN).for_each(|k| (a[i][k] /= d, inv[i][k] /= d).0);
        for r in (0..UNKNOWN).filter(|r| *r != i) {
            let f = a[r][i];
            (0..UNKNOWN).for_each(|k| (a[r][k] -= f * a[i][k], inv[r][k] -= f * inv[i][k]).0);
        }
    }
    Some(inv)
}

/// Head and waist swaying together: which way one's space is turned against the other's. A few millimetres tell.
#[derive(Clone, Debug, Default)]
struct Sway {
    past: VecDeque<(f32, Vec3, Vec3, Quat)>,
    dot: f32,
    cross: f32,
    head: f32,
    waist: f32,
    long: f32,
}
impl Sway {
    const LAG: f32 = 0.35;
    fn see(&mut self, head: Vec3, t: &Pose, dt: f32) {
        self.past.iter_mut().for_each(|p| p.0 += dt);
        self.past.push_back((0.0, head, t.at, t.turn));
        while self.past.len() > 2 && self.past[1].0 > Self::LAG {
            self.past.pop_front();
        }
        let (ago, h, w, q) = self.past[0];
        let k = (-dt / 9.0).exp();
        for v in [&mut self.dot, &mut self.cross, &mut self.head, &mut self.waist, &mut self.long] {
            *v *= k;
        }
        let (dh, dw) = (head - h, t.at - w);
        // Someone who bends or turns moves the two apart.
        if ago < Self::LAG * 0.8 || dh.y.abs() > 0.012 || q.angle_between(t.turn) > 0.10 {
            return;
        }
        let (a, b) = (Vec2::new(dw.x, dw.z), Vec2::new(dh.x, dh.z));
        self.dot += a.dot(b) * dt;
        // (A turn about the vertical takes +Z to +X.)
        self.cross += (a.y * b.x - a.x * b.y) * dt;
        self.long += dt;
        self.head += b.length_squared() * dt;
        self.waist += a.length_squared() * dt;
    }
    /// The turn, and how sure that is.
    fn says(&self) -> (f32, f32) {
        // What a tracker's own noise of half a millimetre comes to.
        let noise = 7e-7 * self.long.max(1e-3);
        let alike = self.dot.hypot(self.cross) / (self.head * self.waist).sqrt().max(1e-12);
        let enough = smooth(self.head.min(self.waist * 2.0) / (noise * 5.0) - 0.6) * smooth(self.long / 1.2 - 0.25);
        (self.cross.atan2(self.dot), smooth((alike - 0.72) / 0.2) * enough)
    }
}

/// Somebody who sits and goes far, by the stick or in a car: they and what is strapped on them go the same way, and over some metres of that a few
/// degrees are plain. (Whoever stands is told by [`Fit`] as they go.)
#[derive(Clone, Copy, Debug, Default)]
struct Ride {
    /// Where they were as it began, in the room and in the other space; how upright; and where their waist was from under their head, ahead being Z.
    from: Option<(Vec2, Vec2, f32, Vec2)>,
}
impl Ride {
    const FAR: f32 = 3.0;
    /// Which way the space is turned, and where the waist is from under the head. `there`: where the waist is taken to be.
    fn says(&mut self, s: &Someone, own: Vec3, there: Vec3) -> Option<(f32, Vec2)> {
        let own = Vec2::new(own.x, own.z);
        if s.up > 0.94 || self.from.is_none_or(|f| (f.2 - s.up).abs() > 0.06) {
            let off = Vec2::new(there.x, there.z) - s.middle;
            self.from = (s.up <= 0.94).then(|| (s.middle, own, s.up, Vec2::from_angle(s.yaw).rotate(off)));
            return None;
        }
        let from = self.from?;
        let (a, b) = (own - from.1, s.middle - from.0);
        let as_far = (a.length() / b.length().max(1e-3) - 1.0).abs() < 0.10;
        // (A turn about the vertical takes +Z to +X.)
        (b.length() > Self::FAR && as_far).then(|| ((a.y * b.x - a.x * b.y).atan2(a.dot(b)), Vec2::from_angle(-s.yaw).rotate(from.3)))
    }
}

/// Where people's feet are: between them is under the body, a little ahead, for a tracker sits before the ankle. Over the last
/// seconds, for nobody stands quite so at any one moment. It places a space, whichever way that is turned, until movement does.
#[derive(Clone, Copy, Debug, Default)]
struct Rest {
    /// The middle between the feet's trackers, in their own space, over the ground.
    own: Vec3,
    /// Where that belongs in the room.
    room: Vec3,
    long: f32,
    last: Option<Vec2>,
}
impl Rest {
    fn see(&mut self, own: Vec3, s: &Someone, dt: f32) {
        let ahead = Vec2::new(s.yaw.sin(), s.yaw.cos()) * 0.03 * s.eyes / 1.6;
        let room = Vec3::new(s.middle.x + ahead.x, 0.0, s.middle.y + ahead.y);
        // Whoever has walked on is somewhere else: a turn that is a little off would carry their feet away from there.
        let gone = self.last.replace(s.middle).map_or(0.0, |l| l.distance(s.middle));
        self.long = (self.long * (1.0 - gone / 0.25).max(0.0) + dt).min(6.0);
        let k = (dt / self.long).min(1.0);
        self.own += (Vec3::new(own.x, 0.0, own.z) - self.own) * k;
        self.room += (room - self.room) * k;
    }
    /// As it is, that space has their feet under them, as far as it is known.
    fn fits(&self) -> bool {
        self.long == 0.0 || self.own.distance(self.room) < 0.2
    }
    /// Where something of that space is over the ground of the room, the space turned by `yaw`.
    fn at(&self, yaw: f32, own: Vec3) -> Option<Vec3> {
        (self.long > 0.0).then(|| Space::over(yaw, self.own, self.room).at(own))
    }
}

/// What is known of one tracking system that is not the headset's.
#[derive(Clone, Debug)]
pub struct Line {
    pub system: u64,
    /// Where it is drawn now, on the way to `goal`.
    pub now: Space,
    goal: Space,
    told: Told,
    /// It is the headset's own space already.
    pub same: bool,
    /// Taken up from another day ([`Line::known`]).
    recalled: bool,
    /// How long it has been lined up by the driver and its trackers were nowhere near the person all the same, seconds: that line-up is of a play
    /// space that is gone.
    absurd: f32,
    /// How long nobody could say where it is, and how long what was said had its trackers away from the person.
    unsaid: f32,
    astray: f32,
    /// It is taken for the headset's own because that makes sense, and how they move says so too: standing, half a turn looks like none.
    proven: bool,
    /// Two feet and nothing else: how they go along with the head.
    steps: Fit,
    /// How long it has been so, or has not.
    agrees: f32,
    pub sure: f32,
    settled: bool,
    home: bool,
    fit: Fit,
    /// The body's middle on the waist's tracker as the fit has it, and whether that was asked with the space known: solved again only once more was
    /// seen, for it is asked for several times a picture.
    mid: Option<(bool, Option<Vec3>)>,
    sway: Sway,
    rest: Rest,
    ride: Ride,
    /// How far the place that movement tells has taken over from where feet belong, 0 to 1.
    placed: f32,
    /// How long the body has not followed it, seconds.
    unused: f32,
    seen: f32,
    look: f32,
    /// The lowest its trackers get, in its own space: the feet as they stand.
    low: Vec<(u32, f32)>,
    before: Vec<(u32, Vec3)>,
    /// Its trackers are let go for a moment: it is about to be somewhere else, and nobody is to be swung round.
    blind: f32,
    /// Since that was last, seconds.
    hopped: f32,
    /// How often that has been.
    pub hops: u32,
    /// How often its trackers were hidden to be somewhere else at once.
    pub moves: u32,
    /// The driver says it has lined it up.
    lined: bool,
    /// How often its trackers were all somewhere else at once: what was seen of them before is in a space that is gone.
    pub leaps: u32,
}

/// One tracker of the system, in its own space.
#[derive(Clone, Copy, Debug)]
pub struct Own {
    pub id: u32,
    pub pose: Pose,
    /// What SteamVR says it is on: a hint, for that is often of another day.
    pub said: Option<usize>,
    /// What the person has calibrated it for.
    pub is: Option<usize>,
    pub alive: who::Alive,
    /// Taken for a part of them, or SteamVR says it is one.
    pub known: bool,
}

impl Line {
    pub fn new(system: u64) -> Self {
        Self {
            system,
            now: Space::SAME,
            goal: Space::SAME,
            told: Told::Standing,
            same: false,
            recalled: false,
            absurd: 0.0,
            unsaid: 0.0,
            astray: 0.0,
            proven: false,
            steps: Fit::default(),
            agrees: 0.0,
            sure: 0.0,
            settled: false,
            home: false,
            fit: Fit::default(),
            mid: None,
            sway: Sway::default(),
            rest: Rest::default(),
            ride: Ride::default(),
            placed: 0.0,
            unused: 1e3,
            seen: 0.0,
            // (The first picture says where they are.)
            look: UNSURE,
            low: vec![],
            before: vec![],
            blind: 0.0,
            hopped: 1e3,
            hops: 0,
            moves: 0,
            lined: false,
            leaps: 0,
        }
    }

    /// Lined up before, and so still as far as is seen: it goes on from there, and movement puts right what is off.
    pub fn known(system: u64, space: Space) -> Self {
        Self { now: space, goal: space, told: Told::Swaying, sure: 0.6, settled: true, recalled: true, ..Self::new(system) }
    }

    /// By what it is lined up; none: it is the headset's own.
    pub fn by(&self) -> Option<LinedBy> {
        (!self.home).then(|| match (self.settled, self.same && self.lined, self.lined, self.recalled) {
            (false, ..) => LinedBy::Nobody,
            (_, true, ..) => LinedBy::Driver,
            (_, _, true, _) => LinedBy::NotDriver,
            (.., true) => LinedBy::Before,
            _ => LinedBy::Itself,
        })
    }

    pub fn space(&self) -> Space {
        self.goal
    }
    /// Told by how they move.
    pub fn sure(&self) -> bool {
        !self.same && self.told > Told::Standing
    }

    /// Its person has yet to walk about: standing, half a turn looks like none, and where it is is known to some centimetres.
    pub fn wants_steps(&self) -> bool {
        let there = wrap(self.goal.yaw - self.now.yaw).abs() < 0.03 && self.goal.shift.distance(self.now.shift) < 0.05;
        !self.recalled && !if self.same { self.proven } else { self.told == Told::Moving && self.placed > 0.9 && there }
    }

    /// The person's own walking has told where it is, or a calibration of before has.
    pub fn proven(&self) -> bool {
        self.recalled || if self.same { self.proven } else { self.told == Told::Moving }
    }

    /// The driver has put its trackers elsewhere: what was seen of them before is of a place that is gone. (Whoever says so has moved what was kept.)
    pub fn put_elsewhere(&mut self) {
        if !self.home {
            *self = Self { now: self.now, hops: self.hops, moves: self.moves, leaps: self.leaps, ..Self::new(self.system) };
        }
    }

    /// It is the headset's own system: there is nothing to line up.
    pub fn home(&mut self) {
        (self.same, self.settled, self.sure) = (true, true, 1.0);
        (self.goal, self.home, self.proven) = (Space::SAME, true, true);
    }

    /// Who is who may be told from where they are.
    pub fn ready(&self) -> bool {
        self.settled
    }
    /// The body may follow its trackers: which way round they are is known.
    pub fn good(&self) -> bool {
        self.settled && self.blind <= 0.0 && (self.same || self.told > Told::Standing)
    }
    /// Where the body's middle is on the waist's tracker, once they have turned round.
    pub fn middle(&self) -> Option<Vec3> {
        self.mid.filter(|m| m.0 == self.same).map_or_else(|| self.solved(), |m| m.1)
    }
    fn solved(&self) -> Option<Vec3> {
        let f = self.fit.solve(self.same)?;
        (f.middle_within < 0.045 && f.middle.length() < 0.4 && (self.same || f.within < 0.2)).then_some(f.middle)
    }

    fn costs(all: &[Own], s: &Someone, by: Space) -> (Vec<Option<usize>>, f32) {
        let c: Vec<[f32; N]> = all
            .iter()
            .map(|o| {
                let mut c = who::costs(by.at(o.pose.at), s);
                // (SteamVR's roles taken for certain: all three of another day, and trackers that were lined up to centimetres made no sense where they
                // were, so a place 35 cm off was found for them: 2026-12-30.)
                c.iter_mut().enumerate().for_each(|(r, c)| {
                    *c += match (o.is, o.said) {
                        (Some(is), _) if r == is => 0.0,
                        // (Left and right are told by which way they are turned, and that is what is asked here.)
                        (Some(is), _) if is >= 2 && r >= 2 && r / 2 == is / 2 => 0.6,
                        (Some(_), _) => NOBODY,
                        (None, Some(said)) if r != said => 0.6,
                        _ => 0.0,
                    };
                });
                c.iter_mut().enumerate().for_each(|(r, c)| *c += 20.0 * o.alive.lies(r == 2 || r == 3, o.known));
                c
            })
            .collect();
        let (who, cost) = who::assign(&c);
        (who, cost / all.len().max(1) as f32)
    }

    /// `head` is the neck's joint in the room, `all` this system's trackers that are seen, `waist` which of them is the waist (or
    /// what else goes with the trunk).
    /// `lined`: the driver has these trackers in the headset's space, so where SteamVR has them is where they are.
    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, all: &[Own], s: &Someone, head: Vec3, waist: Option<usize>, still: bool, lined: bool, dt: f32) {
        self.on(all, s, head, waist, still, lined, dt);
        if waist.is_some() && self.mid.is_none_or(|m| m.0 != self.same) {
            self.mid = Some((self.same, self.solved()));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn on(&mut self, all: &[Own], s: &Someone, head: Vec3, waist: Option<usize>, still: bool, lined: bool, dt: f32) {
        if all.is_empty() {
            return;
        }
        self.lined = lined;
        if lined && !self.home && !self.is_absurd(all, s, dt) {
            if !self.same || self.now != Space::SAME || self.blind > 0.0 {
                *self = Self { hops: self.hops, moves: self.moves, leaps: self.leaps, ..Self::new(self.system) };
            }
            self.lined = true;
            (self.same, self.proven, self.settled, self.sure, self.agrees) = (true, true, true, 1.0, 1.0);
            self.before = all.iter().map(|o| (o.id, o.pose.at)).collect();
            self.seen += dt;
            self.unused = 0.0;
            if waist.and_then(|w| all.get(w)).filter(|_| s.up > 0.94).is_some_and(|w| self.fit.see(&w.pose, s.middle, dt)) {
                self.mid = None;
            }
            return;
        }
        if !lined {
            self.absurd = 0.0;
        } else if !self.home && self.same {
            // The driver's line-up is of a play space that is gone.
            (self.same, self.proven, self.settled) = (false, false, false);
        }
        // All of them somewhere else at once: the space was moved under them (a line-up was applied, a room set up anew).
        let leapt = all.iter().filter_map(|o| self.before.iter().find(|b| b.0 == o.id).map(|b| b.1.distance(o.pose.at))).fold(f32::INFINITY, f32::min);
        if !self.home && leapt.is_finite() && leapt > 0.25 + 8.0 * dt {
            *self = Self { now: self.now, hops: self.hops, moves: self.moves, leaps: self.leaps + 1, absurd: self.absurd, ..Self::new(self.system) };
        }
        self.before = all.iter().map(|o| (o.id, o.pose.at)).collect();
        for o in all {
            match self.low.iter_mut().find(|l| l.0 == o.id) {
                // (It forgets slowly: somebody may have stood on a step.)
                Some(l) => l.1 = (l.1 + 0.004 * dt).min(o.pose.at.y),
                None => self.low.push((o.id, o.pose.at.y)),
            }
        }
        self.seen += dt;
        if let Some(w) = waist.and_then(|w| all.get(w)) {
            self.sway.see(head, &w.pose, dt);
            if s.up > 0.94 && self.fit.see(&w.pose, s.middle, dt) {
                self.mid = None;
            }
        } else if let ([a, b], true) = (all, s.up > 0.94) {
            // Two feet alone: between them is about under the head, and they go where that goes.
            let v = b.pose.at - a.pose.at;
            if v.y.abs() < 0.12 && Vec2::new(v.x, v.z).length() < 0.7 {
                self.steps.see(&Pose::new((a.pose.at + b.pose.at) * 0.5, Quat::IDENTITY), s.middle, dt);
            }
        }
        if !self.home && s.up > 0.94 {
            if let Some(feet) = self.under(all, 0.12) {
                self.rest.see(feet, s, dt);
            }
        }
        self.unused = if self.good() { 0.0 } else { self.unused + dt };
        self.look += dt;
        if !self.home && self.look >= if self.settled { SURE } else { UNSURE } {
            let dt = std::mem::take(&mut self.look);
            // What lies elsewhere in the room says nothing of where the person is.
            let on = Self::together(all);
            if on.len() == all.len() {
                self.judge(all, s, waist, still, dt);
            } else {
                let near: Vec<Own> = on.iter().map(|i| all[*i]).collect();
                self.judge(&near, s, waist.and_then(|w| on.iter().position(|i| *i == w)), still, dt);
            }
        }
        // (What movement tells of a place is off too, the farther from there the more: nobody's waist is farther from them than theirs can be.)
        self.leash(all, s, waist, 0.0);
        self.ease(all, waist, dt);
        self.leash(all, s, waist, dt);
    }

    /// Whoever walks with a turn that is only guessed takes their trackers along all the same: pulled after them, never left across the room.
    fn leash(&mut self, all: &[Own], s: &Someone, waist: Option<usize>, dt: f32) {
        if self.same || !self.settled {
            return;
        }
        let mid = waist.and_then(|w| all.get(w)).map_or_else(|| Self::middle_of(&Self::together(all).into_iter().map(|i| all[i]).collect::<Vec<_>>()), |w| w.pose.at);
        // (Whoever bends or sits has their hips farther from under their head.)
        let long = 0.25 + 0.6 * (1.0 - s.up).clamp(0.0, 0.8) + if self.told > Told::Standing { 0.3 * stretched(s) } else { 0.0 };
        // (Told by how they walked, it is right but for some centimetres near there.)
        let long = long + if self.told == Told::Moving && self.placed > 0.9 { 0.35 } else { 0.0 };
        let long = long * (s.eyes / 1.6).max(1.0);
        let pull = |space: Space, most: f32| {
            let there = space.at(mid);
            let off = Vec3::new(there.x - s.middle.x, 0.0, there.z - s.middle.y);
            Space { shift: space.shift - (off - off.clamp_length_max(long)).clamp_length_max(most), ..space }
        };
        // (Faster than anybody walks away from it the wrong way round, and nothing that jumps.)
        (self.goal, self.now) = (pull(self.goal, f32::INFINITY), pull(self.now, 5.0 * dt));
    }

    /// Those that are where one person can have them: the most that are within reach of one of them, over the ground. As many here as there: those
    /// that moved last.
    fn together(all: &[Own]) -> Vec<usize> {
        /// From the waist of somebody who sits on the ground, or lies, to their feet.
        const REACH: f32 = 1.3;
        let near = |o: &Own| -> Vec<usize> {
            let v = |a: &Own| Vec2::new(a.pose.at.x - o.pose.at.x, a.pose.at.z - o.pose.at.z).length();
            all.iter().enumerate().filter(|(_, a)| a.is.is_some() || v(a) < REACH).map(|(i, _)| i).collect()
        };
        let still = |g: &[usize]| g.iter().map(|i| all[*i].alive.still).fold(f32::INFINITY, f32::min);
        all.iter().map(near).reduce(|a, b| if b.len() > a.len() || (b.len() == a.len() && still(&b) < still(&a)) { b } else { a }).unwrap_or_default()
    }

    /// The middle of these over the ground, in their own space.
    fn middle_of(all: &[Own]) -> Vec3 {
        (all.iter().map(|o| o.pose.at).sum::<Vec3>() / all.len().max(1) as f32).with_y(0.0)
    }

    /// Lined up by the driver, and yet nowhere near the person who moves them: for a moment, or it was only a step ahead of the headset.
    fn is_absurd(&mut self, all: &[Own], s: &Someone, dt: f32) -> bool {
        let on: Vec<Own> = Self::together(all).into_iter().map(|i| all[i]).collect();
        let mid = Self::middle_of(&on);
        let was = self.absurd > 0.3;
        // (Once it is, it takes more than passing by there to be right again.)
        let far = Vec2::new(mid.x, mid.z).distance(s.middle) > (if was { 0.5 } else { 1.0 } + 0.8 * stretched(s)) * (s.eyes / 1.6).max(1.0);
        let (low, high) = on.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), o| (l.min(o.pose.at.y), h.max(o.pose.at.y)));
        let off = far || low < -0.5 || high > s.eyes * s.up.max(0.5) + 0.4;
        // (What nobody has moved yet may lie on a desk.)
        if off && on.iter().any(|o| o.alive.moved) {
            self.absurd = (self.absurd + dt).min(0.6);
        } else if !off {
            self.absurd = (self.absurd - if was { 0.4 } else { 2.0 } * dt).max(0.0);
        }
        // Turned about somewhere in the room, it is right at that place and nowhere else: whoever passes by there has shown by how they walk that
        // it is not.
        if was && self.told > Told::Standing && (wrap(self.goal.yaw).abs() > 0.25 || self.goal.at(mid).distance(mid) > 0.5) {
            self.absurd = 0.6;
        }
        self.absurd > 0.3
    }

    fn judge(&mut self, all: &[Own], s: &Someone, waist: Option<usize>, still: bool, dt: f32) {
        let step = 0.2;
        let (sway, swayed) = self.sway.says();
        let fit = self.fit.solve(false).filter(|f| f.within < 0.22 && (f.whole - 1.0).abs() < 0.35);
        // What the movement says of the turn, whichever way they stand.
        let moves = match &fit {
            Some(f) => Some((f.yaw, Told::Moving, 1.0 - f.within)),
            None if waist.is_none() && all.len() == 2 => self.steps.solve(false).filter(|f| f.within < 0.15 && (f.whole - 1.0).abs() < 0.35).map(|f| (f.yaw, Told::Moving, 1.0 - f.within)),
            None if swayed > 0.4 => Some((self.squared(all, s, sway, swayed), Told::Swaying, 0.6 * swayed)),
            None => None,
        };
        let (_, plain) = Self::costs(all, s, Space::SAME);
        let turned = moves.map_or(0.0, |m| wrap(m.0).abs());
        // A place that makes sense as it is, and no movement against it.
        let good = plain < 0.42 * NOBODY && self.rest.fits() && turned < if matches!(moves, Some((_, Told::Moving, _))) { 0.25 } else { 0.9 };
        // Someone who sits or bends is told less from how they stand.
        let clear = plain > NOBODY * if s.up > 0.9 { 0.62 } else { 1.0 } || turned > 0.45;
        self.agrees = if good { self.agrees.max(0.0) + step } else if clear { self.agrees.min(0.0) - step } else { self.agrees * 0.8 };
        if self.same {
            // Once it is the same, only something plain tells otherwise.
            if self.agrees < -1.6 {
                (self.same, self.proven) = (false, false);
                self.told = Told::Standing;
            } else {
                (self.goal, self.sure) = (Space::SAME, 1.0);
                self.proven |= good && matches!(moves, Some((_, Told::Moving, _)));
                return;
            }
        }
        if good && (self.agrees > 0.5 || !self.settled) {
            let (_, ours) = Self::costs(all, s, self.goal);
            // (Lined up by how they moved once, it takes more than that half a turn looks like none.)
            let told = self.told == Told::Standing || moves.is_some() || plain + 1.5 < ours;
            if !self.settled || (told && plain < ours + 1.0) {
                (self.same, self.goal, self.sure, self.settled) = (true, Space::SAME, 1.0, true);
                return;
            }
        }
        // Whoever sits or crouches is told better once they stand; but anywhere on them is better than across the room.
        let waits = !self.settled && self.unsaid < 0.4;
        if !self.settled {
            self.unsaid += dt.min(step);
        }
        if s.up < 0.8 && waits {
            return;
        }
        // Heights: the lowest it gets are feet, or what is highest is the waist.
        let Some(stood) = self.stands(all, s, moves.map(|m| m.0)) else { return };
        let (space, cost) = stood;
        if cost > 0.8 * NOBODY && waits {
            return;
        }
        if !self.settled {
            (self.goal, self.now, self.settled) = (space, space, true);
            // Who was told from where they seemed to be before is told anew.
            self.hops += 1;
            self.sure = 0.35;
            return;
        }
        if let Some(w) = waist.and_then(|w| all.get(w)) {
            let there = self.goal.at(w.pose.at);
            if let Some((yaw, off)) = self.ride.says(s, w.pose.at, there) {
                self.goal = Space::over(yaw, w.pose.at, Vec3::new(s.middle.x + off.x, there.y, s.middle.y + off.y));
                (self.told, self.placed, self.sure, self.astray) = (Told::Moving, 1.0, self.sure.max(0.9), 0.0);
                // (What was seen before they left is of a turn that is less sure.)
                (self.fit, self.steps, self.sway, self.rest, self.mid) = (Fit::default(), Fit::default(), Sway::default(), Rest::default(), None);
                return;
            }
        }
        // However they walk with a turn that was guessed: never across the room.
        let mid = waist.and_then(|w| all.get(w)).map_or_else(|| Self::middle_of(all), |w| w.pose.at);
        let there = self.goal.at(mid);
        let gone = Vec2::new(there.x, there.z).distance(s.middle) > (0.8 + 0.5 * stretched(s)) * (s.eyes / 1.6).max(1.0);
        self.astray = if gone { self.astray + step } else { 0.0 };
        if self.astray > 0.5 {
            let to = Space::over(moves.map_or(self.goal.yaw, |m| m.0), mid, Vec3::new(s.middle.x, there.y, s.middle.y));
            (self.goal, self.astray) = (to, 0.0);
            // What said otherwise is not asked again: the next look would put it back, and the one after that here once more, and the body went by its
            // trackers and let go of them every 0.83 s. (Where they sat is known by where it was until now.)
            (self.fit, self.steps, self.sway, self.rest, self.mid) = (Fit::default(), Fit::default(), Sway::default(), Rest::default(), None);
            (self.told, self.placed, self.leaps) = (self.told.min(Told::Swaying), 0.0, self.leaps + 1);
            return;
        }
        let Some((yaw, told, sure)) = moves else {
            // Which way round is not known yet: nothing better than how they stood.
            if self.told == Told::Standing && still && s.up > 0.95 {
                let (_, was) = Self::costs(all, s, self.goal);
                if cost < was - 1.5 {
                    self.goal = space;
                }
            }
            return;
        };
        if told < self.told {
            return;
        }
        let Some(w) = waist.and_then(|w| all.get(w)) else {
            (self.told, self.sure) = (told, sure.max(self.sure));
            // (Not for every step: between two feet that walk is now before the head and now behind it.)
            if wrap(space.yaw - self.goal.yaw).abs() > 0.1 || space.at(mid).distance(self.goal.at(mid)) > 0.12 {
                self.goal = space;
            }
            return;
        };
        let unseen = self.unused > 0.6;
        self.told = told;
        self.sure = sure.max(self.sure);
        // The turn from the movement; the height from the ground; the place from under the head, over all that was seen.
        let high = w.pose.at.y + space.shift.y;
        // Until that is known their feet are under them; or, turned about what is under them, it stays where it is.
        let near = |p: Option<Vec2>| p.is_some_and(|p| p.distance(s.middle) < NEAR);
        let under = self.rest.at(yaw, w.pose.at).filter(|_| near(self.rest.last)).unwrap_or_else(|| {
            let mid = self.under(all, 0.05).unwrap_or(w.pose.at);
            Space::over(yaw, mid, self.goal.at(mid)).at(w.pose.at)
        });
        let room = match &fit {
            Some(f) if told == Told::Moving && near(self.fit.last.map(|l| l.0)) => {
                let on = Quat::from_rotation_y(yaw) * w.pose.at;
                // The surer that is, the more of it; and all of it where no feet say better.
                let sure = if self.rest.long > 0.0 { smooth((0.10 - f.beside(w.pose.turn)) / 0.05) } else { 1.0 };
                self.placed = self.placed.max(sure);
                under.lerp(Vec3::new(on.x + f.shift.x, high, on.z + f.shift.y), self.placed)
            }
            _ => under,
        };
        let room = Vec3::new(room.x, high, room.z);
        // How high the ground is, only somebody who stands tells.
        let room = if s.up > 0.94 { room } else { Vec3::new(room.x, w.pose.at.y + self.goal.shift.y, room.z) };
        let to = Space::over(yaw, w.pose.at, room);
        // Not for every breath.
        let here = to.at(w.pose.at).distance(self.goal.at(w.pose.at));
        if wrap(to.yaw - self.goal.yaw).abs() > 0.02 || here > 0.015 {
            self.goal = to;
        }
        // Nothing followed it so far: it need not be seen to go there. (The other way round, it hops.)
        if unseen && wrap(self.goal.yaw - self.now.yaw).abs() <= 0.5 {
            self.now = self.goal;
        }
    }

    /// The space by how a body stands: every way its trackers could be on one, and which costs least. Where that makes little sense, one of them may
    /// lie beside the person.
    fn stands(&self, all: &[Own], s: &Someone, yaw: Option<f32>) -> Option<(Space, f32)> {
        let whole = self.stands_with(all, s, yaw)?;
        if self.settled || all.len() < 3 || whole.1 < 0.25 * NOBODY || all.iter().any(|o| o.is.is_some()) {
            return Some(whole);
        }
        let n = all.len() as f32;
        let without = |i: usize| {
            let rest: Vec<Own> = all.iter().enumerate().filter(|(k, _)| *k != i).map(|(_, o)| *o).collect();
            let (space, cost) = self.stands_with(&rest, s, yaw)?;
            Some((space, (cost * (n - 1.0) + NOBODY) / n))
        };
        (0..all.len()).filter_map(without).chain([whole]).min_by(|a, b| a.1.total_cmp(&b.1))
    }

    fn stands_with(&self, all: &[Own], s: &Someone, yaw: Option<f32>) -> Option<(Space, f32)> {
        let low = |o: &Own| self.low.iter().find(|l| l.0 == o.id).map_or(o.pose.at.y, |l| l.1);
        let lowest = all.iter().map(low).fold(f32::INFINITY, f32::min);
        let feet: Vec<&Own> = all.iter().filter(|o| low(o) < lowest + 0.09).collect();
        let highest = all.iter().map(|o| o.pose.at.y).fold(f32::NEG_INFINITY, f32::max);
        let mean = |v: &[&Own]| v.iter().map(|o| o.pose.at).sum::<Vec3>() / v.len().max(1) as f32;
        let mut floors = vec![0.065 - feet.iter().map(|o| low(o)).sum::<f32>() / feet.len().max(1) as f32, 0.62 * s.eyes - highest, 0.0];
        if all.len() > 1 {
            floors.push(0.79 * s.eyes - highest);
        }
        // Once it is lined up the feet say where the ground is: one of them in the air is no reason to look for another.
        if self.told > Told::Standing && feet.len() == 2 && all.len() > 2 {
            floors.truncate(1);
        }
        let mut best: Option<(Space, f32)> = None;
        for (n, floor) in floors.into_iter().enumerate() {
            // What is under the head: the trunk's own tracker, or the middle of the feet.
            let trunk = all.iter().filter(|o| (0.5..0.86).contains(&((o.pose.at.y + floor) / s.eyes))).min_by(|a, b| {
                let d = |o: &&Own| ((o.pose.at.y + floor) / s.eyes - 0.62).abs();
                d(a).total_cmp(&d(b))
            });
            let own = trunk.map_or_else(|| mean(&feet), |t| t.pose.at);
            let own = self.under(all, 0.05).filter(|_| n == 0).map_or(own, |m| Vec3::new(m.x, own.y, m.z));
            // The line between two feet, or whatever else is a pair at one height.
            let mut line = None;
            for (i, a) in all.iter().enumerate() {
                for b in &all[i + 1..] {
                    let v = b.pose.at - a.pose.at;
                    let across = Vec2::new(v.x, v.z);
                    if v.y.abs() < 0.12 && (0.10..0.7).contains(&across.length()) && line.is_none_or(|(y, _)| a.pose.at.y < y) {
                        line = Some((a.pose.at.y, across));
                    }
                }
            }
            let ways: Vec<f32> = match (yaw, line) {
                (Some(y), _) => vec![y],
                (None, Some((_, across))) => {
                    // From left to right is the body's right: either of the two may be the left one.
                    let right = across.x.atan2(across.y);
                    [0.0, std::f32::consts::PI].map(|o| wrap(s.yaw + std::f32::consts::FRAC_PI_2 - right + o)).to_vec()
                }
                _ => vec![0.0],
            };
            for way in ways {
                let room = Vec3::new(s.middle.x, own.y + floor, s.middle.y);
                let mut space = Space::over(way, own, room);
                let (who, mut cost) = Self::costs(all, s, space);
                // The feet are under the head as well: between them and the waist.
                let on: Vec<Vec3> = all.iter().zip(&who).filter(|(_, w)| matches!(w, Some(2 | 3))).map(|(o, _)| space.at(o.pose.at)).collect();
                if trunk.is_some() && on.len() == 2 {
                    let off = Vec2::new(on[0].x + on[1].x, on[0].z + on[1].z) * 0.5 - s.middle;
                    space.shift -= Vec3::new(off.x, 0.0, off.y).clamp_length_max(0.15) * 0.35;
                    cost = Self::costs(all, s, space).1;
                }
                // Of two that are as good, the one that turns less; and feet on the ground before a guess from above.
                let cost = cost + 0.15 * way.abs() + if n == 0 { 0.0 } else { 0.4 };
                if best.is_none_or(|b| cost < b.1) {
                    best = Some((space, cost));
                }
            }
        }
        best
    }

    /// Between two feet that stand, or are not lifted more than this: a tracker on a belly is farther from the middle of a body than
    /// those are.
    fn under(&self, all: &[Own], lifted: f32) -> Option<Vec3> {
        let low = |o: &Own| self.low.iter().find(|l| l.0 == o.id).map_or(o.pose.at.y, |l| l.1);
        let lowest = all.iter().map(low).fold(f32::INFINITY, f32::min);
        let mut feet = all.iter().filter(|o| low(o) < lowest + 0.09 && o.pose.at.y < lowest + lifted);
        let (a, b) = (feet.next()?, feet.next()?);
        let v = a.pose.at - b.pose.at;
        (feet.next().is_none() && all.len() > 2 && Vec2::new(v.x, v.z).length() < 0.6).then_some((a.pose.at + b.pose.at) * 0.5)
    }

    /// A turn told by a sway is a rough one; the line between the feet says the same to a few degrees, but for which end is which.
    /// (Not to be leant on where the sway itself is sure: one foot is before the other often enough.)
    fn squared(&self, all: &[Own], s: &Someone, sway: f32, sure: f32) -> f32 {
        let low = |o: &Own| self.low.iter().find(|l| l.0 == o.id).map_or(o.pose.at.y, |l| l.1);
        let lowest = all.iter().map(low).fold(f32::INFINITY, f32::min);
        let feet: Vec<Vec3> = all.iter().filter(|o| low(o) < lowest + 0.09 && o.pose.at.y < lowest + 0.12).map(|o| o.pose.at).collect();
        let [a, b] = feet[..] else { return sway };
        let v = b - a;
        if !(0.10..0.7).contains(&Vec2::new(v.x, v.z).length()) {
            return sway;
        }
        let yaw = s.yaw + std::f32::consts::FRAC_PI_2 - v.x.atan2(v.z);
        let off = [0.0, std::f32::consts::PI].map(|o| wrap(yaw + o - sway));
        let near = if off[0].abs() < off[1].abs() { off[0] } else { off[1] };
        // Feet do not always stand square to where the head looks.
        if near.abs() < 0.8 { wrap(sway + near * (0.7 - 0.4 * sure)) } else { sway }
    }

    /// Goes to its goal so that nobody sees it go: about the waist, slowly; or, from the other side of the room, unseen.
    fn ease(&mut self, all: &[Own], waist: Option<usize>, dt: f32) {
        self.hopped += dt;
        if self.blind > 0.0 {
            self.blind -= dt;
            if self.blind <= 0.0 {
                self.now = self.goal;
                self.hops += 1;
            }
            return;
        }
        if self.now == self.goal {
            return;
        }
        let own = waist.and_then(|w| all.get(w)).or(all.first()).map_or(Vec3::ZERO, |o| o.pose.at);
        let (from, to) = (self.now.at(own), self.goal.at(own));
        let turn = wrap(self.goal.yaw - self.now.yaw);
        if (turn.abs() > 0.5 || to.distance(from) > 0.35) && self.hopped > HOPS_EVERY {
            (self.blind, self.hopped) = (0.45, 0.0);
            self.moves += 1;
            return;
        }
        let k = 1.0 - (-dt / 0.5).exp();
        let yaw = (turn * k).clamp(-0.9 * dt, 0.9 * dt);
        let shift = ((to - from) * k).clamp_length_max(0.5 * dt);
        if turn.abs() < 1e-3 && to.distance(from) < 5e-4 {
            self.now = self.goal;
        } else {
            self.now = Space::over(wrap(self.now.yaw + yaw), own, from + shift);
        }
    }
}
