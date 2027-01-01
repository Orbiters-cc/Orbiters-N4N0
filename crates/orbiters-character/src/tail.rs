//! What a tail does whatever is played: the shape it hangs in when nobody asks anything of it, a life of its own, the counterweight
//! it is to the hips, and what it does not go through. An animation says the rest ([`crate::pose::Tail`]); the PhysBones swing
//! round all of it.
use crate::anim::smooth;
use crate::frame::Frame;
use crate::physdata::PhysBoneSettings;
use crate::pose::Tail;
use crate::rig::Part;
use glam::{Quat, Vec3};
use std::f32::consts::TAU;

/// How many parts [`Tail::parts`] has.
const PARTS: usize = 8;

/// Turns up of each bone, degrees, that make a tail modelled as a rod hang as one does: it goes on from the back, falls, and its
/// tip turns up a little. `at`: its bones at rest, hip heights, base to tip. One modelled with a shape of its own keeps that.
/// `seen` is how much of that length has anything on it: the shape is made in that part.
pub(crate) fn at_rest(at: &[Vec3], seen: f32) -> Vec<f32> {
    let n = at.len();
    let ways: Vec<Vec3> = at.windows(2).map(|p| p[1] - p[0]).collect();
    let long: f32 = ways.iter().map(|w| w.length()).sum::<f32>() * seen;
    if n < 3 || long < 1e-3 {
        return vec![0.0; n];
    }
    let bent: f32 = ways.windows(2).filter(|w| w[0].length().min(w[1].length()) > 1e-4).map(|w| w[0].angle_between(w[1]).to_degrees()).sum();
    let rod = 1.0 - smooth((bent - 15.0) / 60.0);
    let up = |d: Vec3| d.y.atan2(d.x.hypot(d.z)).to_degrees();
    let all = up(at[n - 1] - at[0]);
    // One modelled up or down stays about there.
    let leans = if all > 15.0 { all - 15.0 } else { (all + 35.0).min(0.0) * 0.5 };
    // A stump only perks up a little.
    let k = smooth((long - 0.25) / 0.55);
    // The longer it is the flatter it falls: it ends over the ground.
    let (falls, all_of_it) = ((0.95 / long).min(1.0).powf(1.6), (1.9 / long).min(1.0));
    let hangs = |s: f32| {
        const SIDE: [(f32, f32); 5] = [(0.0, -20.0), (0.25, -50.0), (0.45, -75.0), (0.70, -55.0), (1.0, 20.0)];
        let i = SIDE.iter().rposition(|k| k.0 <= s).unwrap_or(0).min(SIDE.len() - 2);
        let (a, b) = (SIDE[i], SIDE[i + 1]);
        let is = a.1 + (b.1 - a.1) * ((s - a.0) / (b.0 - a.0)).min(1.0);
        (-20.0 + (is + 20.0) * if is < -20.0 { falls } else { 1.0 }) * all_of_it
    };
    // (A bone lies as the tail does at its middle, the last one too, which goes on beyond its joint: with few of them the tip would
    // snap up at one joint.)
    let own = |i: usize| ways.get(i).map_or(ways[n - 2].length() * 0.8, |w| w.length());
    let whole = long + own(n - 1) * seen;
    let (mut done, mut had, mut out) = (0.0, 0.0f32, vec![]);
    for i in 0..n {
        let s = ((had + own(i) * 0.5) / whole).min(1.0);
        let is = up(ways[i.min(n - 2)]);
        let to = ((hangs(s) * k + 8.0 * (1.0 - k)) + leans - is) * rod;
        out.push(to - done);
        done = to;
        had += own(i);
    }
    out
}

/// The PhysBone of a tail that has none.
pub(crate) fn swings(root: usize) -> PhysBoneSettings {
    PhysBoneSettings {
        object: "Tail".into(),
        enabled: true,
        version: 1,
        integration_type: 1,
        root,
        pull: 0.2,
        spring: 0.35,
        stiffness: 0.2,
        limit_type: 1,
        max_angle_x: 60.0,
        allow_grabbing: 1,
        grab_movement: 0.8,
        is_animated: true,
        ..PhysBoneSettings::default()
    }
}

/// Something a tail lies on, or goes round: a box with its edges rounded, stage space, hip heights.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub mid: Vec3,
    pub half: Vec3,
    /// Degrees, as a root's.
    pub yaw: f32,
    pub round: f32,
}
impl Block {
    /// How far `p` is from its skin and the way out there: below 0 inside.
    pub(crate) fn off(&self, p: Vec3) -> (f32, Vec3) {
        let q = Quat::from_rotation_y(self.yaw.to_radians());
        let v = q.inverse() * (p - self.mid);
        let core = (self.half - Vec3::splat(self.round)).max(Vec3::ZERO);
        let d = v.abs() - core;
        let sign = Vec3::new(1f32.copysign(v.x), 1f32.copysign(v.y), 1f32.copysign(v.z));
        let out = d.max(Vec3::ZERO);
        let far = out.length();
        if far > 1e-5 {
            return (far - self.round, q * (out / far * sign));
        }
        let deep = d.max_element();
        let way = if d.y == deep { Vec3::Y } else if d.x == deep { Vec3::X } else { Vec3::Z };
        (deep - self.round, q * (way * sign))
    }
}

/// The avatar's own tail as it was modelled.
#[derive(Clone, Debug, Default)]
pub struct Shape {
    /// From each bone to the next one, hip heights, and once more on from the last.
    pub along: Vec<Vec3>,
    /// Half its thickness at each bone, hip heights.
    pub thick: Vec<f32>,
    /// What each bone turns up, degrees, for one modelled as a rod to hang as a tail does.
    pub(crate) hangs: Vec<f32>,
    /// How much of its length has fur or skin on it: some have many bones more than that.
    pub seen: f32,
}
/// How a tail nobody asks anything of falls from hips turned like that: 1 as from one who stands, and 1 toward the feet along what
/// it lies on, on its back or its belly.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Rests {
    hangs: f32,
    lies: f32,
}
impl Rests {
    pub fn of(pelvis: Quat) -> Self {
        let (up, back) = ((pelvis * Vec3::Y).y, (pelvis * Vec3::Z).y.abs());
        Self { hangs: smooth((up - 0.15) / 0.55), lies: smooth((back - 0.74) / 0.22) }
    }
}
impl Shape {
    fn at_rest(&self, r: Rests, i: usize) -> f32 {
        // (Round the first quarter of it.)
        let n = (self.shown() / 4).max(1);
        self.hangs[i] * r.hangs - if i < n { 84.0 / n as f32 * r.lies } else { 0.0 }
    }
    /// How many of its bones are in the part one sees.
    pub fn shown(&self) -> usize {
        let (end, mut had) = (self.long() * if self.seen > 0.0 { self.seen } else { 1.0 }, 0.0);
        let n = self.along.iter().take_while(|v| {
            let before = had < end - 1e-4;
            had += v.length();
            before || end < 1e-4
        });
        n.count().max(2).min(self.along.len())
    }
    /// All of it.
    pub fn long(&self) -> f32 {
        self.along.iter().map(|v| v.length()).sum()
    }
}

impl Tail {
    /// What bone `i` of such a tail turns against the one before it, (up, right).
    pub(crate) fn turn_at(&self, shape: &Shape, rests: Rests, i: usize) -> [f32; 2] {
        // (Where nothing hangs on it any more a bend is not seen: it goes straight on.)
        let n = shape.shown();
        if i >= n {
            return [0.0; 2];
        }
        let share = PARTS as f32 / n.max(1) as f32;
        let (k, fr) = part_at(i, n);
        let (a, c) = (self.parts[k], self.parts[(k + 1).min(PARTS - 1)]);
        let one = |x: usize| (a[x] + (c[x] - a[x]) * fr) * share;
        let first = if i == 0 { [self.lift, self.side] } else { [0.0; 2] };
        [shape.at_rest(rests, i) + one(0) + self.curl / n as f32 + first[0], one(1) + self.sway / n as f32 + first[1]]
    }
}

/// Which part bone `i` of `n` is at, and how far on the way to the next.
fn part_at(i: usize, n: usize) -> (usize, f32) {
    let at = i as f32 / (n.max(2) - 1) as f32 * (PARTS - 1) as f32;
    ((at.floor() as usize).min(PARTS - 1), at.fract())
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Capsule(pub Vec3, pub Vec3, pub f32);
impl Capsule {
    /// The way out of it and how far, for a ball there.
    pub fn out(&self, p: Vec3, r: f32) -> Option<Vec3> {
        let d = self.1 - self.0;
        let k = ((p - self.0).dot(d) / d.length_squared().max(1e-8)).clamp(0.0, 1.0);
        let v = p - (self.0 + d * k);
        let far = v.length();
        (far < self.2 + r).then(|| v / far.max(1e-4) * (self.2 + r - far))
    }
}
pub(crate) const ROUND: usize = 7;
/// Its own trunk and legs: `at` says where a part is, all in one measure with `unit` a hip height.
pub(crate) fn body(b: &crate::measure::Body, unit: f32, at: impl Fn(Part) -> Vec3) -> [Capsule; ROUND] {
    use Part::*;
    let wide = (b.hip_side / crate::measure::Body::REFERENCE.hip_side).clamp(0.7, 1.6) * unit;
    let [l, r] = [(ThighL, ShinL, FootL, BallL), (ThighR, ShinR, FootR, BallR)].map(|(hip, knee, ankle, ball)| {
        let (h, k, a, b) = (at(hip), at(knee), at(ankle), at(ball));
        [Capsule(h, k, 0.075 * wide), Capsule(k, a, 0.050 * wide), Capsule(a, b, 0.035 * wide)]
    });
    [Capsule(at(Hips), at(Chest), b.waist_front * 0.85 * unit), l[0], l[1], l[2], r[0], r[1], r[2]]
}

/// The gap between the legs, as they are seen from the front: a hanging tail stays out of it.
pub(crate) struct Gap {
    /// Hip, knee and ankle of both, metres.
    pub legs: [[Vec3; 3]; 2],
    /// How the hips are turned.
    pub hips: Quat,
    /// A hip height.
    pub unit: f32,
    /// Where they are seen from.
    pub eye: Vec3,
}
impl Gap {
    /// How far across the picture that is, metres where the hips are: what is behind them is nearer to the middle.
    fn across(&self, p: Vec3) -> f32 {
        let hips = (self.legs[0][0].z + self.legs[1][0].z) * 0.5;
        self.eye.x + (p.x - self.eye.x) * (self.eye.z - hips).max(0.1) / (self.eye.z - p.z).max(0.1)
    }
    /// How much farther out something so thick would have to be there, metres, for a tail on that side of the picture.
    fn lacks(&self, p: Vec3, thick: f32, side: f32) -> f32 {
        let hip = self.legs[0][0].y.min(self.legs[1][0].y);
        // (Just under the hips it may be as far in as it is there: so it is moved over little by little as it comes down.)
        let low = ((hip - p.y) / (0.12 * self.unit).max(1e-4)).clamp(0.0, 1.0);
        if low <= 0.0 {
            return -1.0;
        }
        let at = |l: &[Vec3; 3]| {
            let (a, b) = if p.y > l[1].y { (l[0], l[1]) } else { (l[1], l[2]) };
            self.across(a + (b - a) * ((a.y - p.y) / (a.y - b.y).max(1e-3)).clamp(0.0, 1.0)) * side
        };
        at(&self.legs[0]).max(at(&self.legs[1])) + thick * 0.35 - self.across(p) * side - (1.0 - low) * 0.6 * self.unit
    }
}
/// Turned all the way out of the gap a tail goes so far round toward that side, and is lifted so far, degrees.
const ROUND_TO: f32 = 80.0;
const LIFTED: f32 = 45.0;
/// Who goes about has it out of there no faster than this, a second: a tail that is somewhere else from one picture to the next is
/// worse than one that passes behind the legs while they spin round.
const GOES: f32 = 3.0;
/// The least of 0 to 1 that does, as fine as a third of a degree; all of it where nothing does.
fn least(does: impl Fn(f32) -> bool) -> f32 {
    if does(0.0) {
        return 0.0;
    }
    const STEPS: u32 = 16;
    let first = (1..=STEPS).map(|i| i as f32 / STEPS as f32).find(|k| does(*k)).unwrap_or(1.0);
    let (mut lo, mut hi) = (first - 1.0 / STEPS as f32, first);
    for _ in 0..4 {
        let mid = (lo + hi) * 0.5;
        if does(mid) { hi = mid } else { lo = mid }
    }
    hi
}

/// Seconds each of the eight parts is behind the one before it.
const LATE: f32 = 0.075;

/// How far aside a hanging tail is at least, degrees.
const BESIDE: f32 = 40.0;

/// How much of a sway, which is spread over all of it, counts as being aside.
const SWAYS: f32 = 0.3;
/// And how much of a turn of the hips does.
const TURNS: f32 = 0.4;

/// How far to its own right a tail like that is, degrees: a bend at the base takes all of it there, one near the tip only the tip.
fn aside(t: &Tail) -> f32 {
    let from = |i: usize| 1.0 - i as f32 / PARTS as f32;
    let bends = t.parts.iter().enumerate().map(|(i, p)| p[1] * from(i)).sum::<f32>() * PARTS as f32 / (0..PARTS).map(from).sum::<f32>();
    t.side + SWAYS * (t.sway + bends)
}
/// How far the hips are turned to their right, degrees, away from the front.
fn turned(f: &Frame) -> f32 {
    let turn = f.root.yaw + f.pose.pelvis.yaw;
    turn - 360.0 * (turn / 360.0).round()
}

/// Follows without a jerk and does not swing over.
#[derive(Clone, Copy, Debug, Default)]
struct Eases {
    x: f32,
    v: f32,
}
impl Eases {
    /// `w`: how stiff, radians a second.
    fn toward(&mut self, to: f32, w: f32, dt: f32) {
        let (off, e) = (self.x - to, (-w * dt).exp());
        let b = self.v + w * off;
        (self.x, self.v) = (to + (off + b * dt) * e, (self.v - w * b * dt) * e);
    }
}

/// What it does by itself.
#[derive(Clone, Debug)]
pub(crate) struct Living {
    /// Seconds, its own: an idle that begins again does not take it back.
    now: f32,
    /// Where its two slow waves are, turns.
    across: f32,
    nods: f32,
    /// The side it is on for now, and when it thinks of another.
    side: Eases,
    to: f32,
    until: f32,
    /// A flick of its tip, seconds since, and which way.
    flick: (f32, f32),
    next_flick: f32,
    count: u32,
    /// What comes in at its root and runs down it: (up, right) for each part.
    runs: [[f32; 2]; PARTS],
    /// The hips a frame ago and where they are most of the time: place, and turn to the right.
    hips: Option<(Vec3, f32)>,
    mean: (f32, f32),
    rise: f32,
    /// Hanging down it keeps to one side of the legs: which, how much further aside for that, where the animation has it for the most
    /// part, and how much it walks.
    keeps: f32,
    on: Eases,
    aside: Eases,
    has: f32,
    walks: f32,
    /// How it was turned a frame ago, degrees.
    faced: f32,
    /// In an animation it is on one side from beginning to end: what is written for the other one is done the other way round, -1.
    stays: bool,
    own: f32,
    mirror: Eases,
    /// How far it is turned out of the [`Gap`], and on which side of the picture it is.
    clear: f32,
    seen: f32,
    /// How much of the turn to the other side is left.
    other: f32,
    /// Seconds a hand has had it, and how much it has it, 1 all: it takes over and lets go little by little.
    grip: f32,
    hand: f32,
}
impl Default for Living {
    fn default() -> Self {
        Self {
            now: 0.0,
            across: 0.0,
            nods: 0.3,
            side: Eases::default(),
            to: 1.0,
            until: 3.0,
            flick: (9.0, 1.0),
            next_flick: 2.6,
            count: 0,
            runs: [[0.0; 2]; PARTS],
            hips: None,
            mean: (0.0, 0.0),
            rise: 0.0,
            keeps: 1.0,
            on: Eases::default(),
            aside: Eases::default(),
            has: 0.0,
            walks: 0.0,
            faced: 0.0,
            stays: false,
            own: 0.0,
            mirror: Eases { x: 1.0, v: 0.0 },
            clear: 0.0,
            seen: 1.0,
            other: 0.0,
            grip: 0.0,
            hand: 0.0,
        }
    }
}

impl Living {
    /// From the beginning of an animation: the same every time.
    pub fn forget(&mut self) {
        *self = Self::default();
    }
    /// It stays on one side in what begins now. `first`: its first frame, `then`: one of what it does for good. Whoever is turned aside
    /// for good has it behind, on the far side of the picture; so has who comes in from the side, and it stays there at the front.
    pub fn stays(&mut self, first: &Frame, then: &Frame) {
        let (comes, turn) = (turned(first), turned(then));
        let to = if turn.abs() > 28.0 {
            -turn
        } else if comes.abs() > 35.0 {
            -comes
        } else {
            aside(&then.pose.tail) - TURNS * turn
        };
        (self.stays, self.keeps) = (true, if to < 0.0 { -1.0 } else { 1.0 });
    }
    /// Whoever goes about by themselves is on no stage that is looked at from one place.
    pub fn free(&mut self) {
        self.stays = false;
    }
    pub fn is_free(&self) -> bool {
        !self.stays
    }
    /// After everything that swings it: all of the tail turns at its root as far as it has to for none of it to be between the legs.
    /// `at`: its bones that are seen, metres, and `thick`: half of it at each. A hand that has it has it wherever it likes.
    pub fn clears(&mut self, gap: &Gap, at: &[Vec3], thick: &[f32], held: bool, dt: f32) -> Quat {
        let root = at[0];
        // (A click is over before a hand would have it.)
        self.grip = if held { self.grip + dt } else { 0.0 };
        let has = self.grip > 0.13;
        self.hand = if has { (self.hand + dt / 0.15).min(1.0) } else { (self.hand - dt / 0.5).max(0.0) };
        // Behind the hips and to its side, as seen from the front. While that goes over from one side to the other it passes.
        let back = gap.hips * Vec3::NEG_Z;
        let x = (gap.hips * Vec3::new(0.77 * self.on.x, 0.0, -0.64)).x;
        if x * self.seen < 0.0 {
            self.seen = -self.seen;
            // (Who goes about has it still turned out to the other side: that goes back by and by, not over at once.)
            if !self.stays {
                std::mem::swap(&mut self.clear, &mut self.other);
            }
        }
        let side = self.seen;
        let counts = smooth(x.abs() / 0.22) * smooth(((gap.hips * Vec3::Y).y - 0.1) / 0.3) * (1.0 - smooth(self.hand));
        // Round by way of its back, up to that side and not past it.
        let mid = at.iter().skip(1).fold(Vec3::ZERO, |sum, p| sum + (*p - root));
        let to = |side: f32, mid: Vec3, k: f32| {
            let on = |v: Vec3| (v.z * -side).atan2(v.x * side).to_degrees();
            let way = if on(back) < 0.0 { -1.0 } else { 1.0 };
            let round = (ROUND_TO * k).min((on(mid) * way).max(0.0)) * way;
            Quat::from_rotation_z((LIFTED * k * side).to_radians()) * Quat::from_rotation_y(-round.to_radians())
        };
        self.other *= (-dt * (4.0 + 6.0 * self.hand)).exp();
        let before = if self.other < 1e-3 { Quat::IDENTITY } else { to(-side, mid, self.other) };
        let turn = |k: f32| to(side, before * mid, k) * before;
        let clear = |k: f32| at.iter().zip(thick).skip(1).all(|(p, t)| gap.lacks(root + turn(k) * (*p - root), *t, side) <= 0.0);
        let needs = if counts > 0.0 { least(clear) * counts } else { 0.0 };
        // It goes back slowly: what swings does not come along with each swing.
        let needs = if self.stays { needs } else { needs.min(self.clear + GOES * dt) };
        self.clear = needs.max(self.clear + (needs - self.clear) * (1.0 - (-dt * (2.0 + 8.0 * self.hand)).exp()));
        if self.clear < 1e-3 { before } else { turn(self.clear) }
    }

    /// The stage's origin has moved by this, hip heights: the hips have not.
    pub fn carry(&mut self, by: Vec3) {
        if let Some((at, _)) = &mut self.hips {
            *at += by;
        }
    }

    /// Whoever stands has the hanging tail beside the legs, not between them: further aside where the animation leaves it in the middle.
    /// It changes sides only when the animation does for good. `at`: where the hips are. Says how much it hangs there.
    fn beside(&mut self, f: &mut Frame, at: Vec3, held: f32, dt: f32) -> f32 {
        let first = self.hips.is_none();
        let ease = |x: &mut f32, to: f32, secs: f32| *x += (to - *x) * if first { 1.0 } else { 1.0 - (-dt / secs).exp() };
        // How it is turned in a moment, the way it turns now: a tail is slow to follow.
        let now = turned(f);
        let by = if first || dt <= 0.0 { 0.0 } else { now - self.faced - 360.0 * ((now - self.faced) / 360.0).round() };
        let soon = now + (by / dt.max(1e-3) * 0.15).clamp(-40.0, 40.0);
        self.faced = now;
        if !self.stays {
            // (Who goes about has it behind once they turn aside, and keeps it on that side when they turn back.)
            let to = if soon.abs() > 28.0 { -soon } else if first { aside(&f.pose.tail) - TURNS * soon } else { self.keeps };
            self.keeps = if to < 0.0 { -1.0 } else { 1.0 };
        }
        ease(&mut self.own, aside(&f.pose.tail), 2.2);
        let same = self.own * self.keeps;
        let to = if first && same < 0.0 || same < -4.0 { -1.0 } else if first || same > 4.0 { 1.0 } else { 1f32.copysign(self.mirror.x) };
        if first {
            self.mirror = Eases { x: to, v: 0.0 };
        } else {
            self.mirror.toward(to, 5.0, dt);
        }
        let (t, m) = (&mut f.pose.tail, self.mirror.x);
        (t.side, t.sway) = (t.side * m, t.sway * m);
        t.parts.iter_mut().for_each(|p| p[1] *= m);
        let t = &f.pose.tail;
        // (As it is seen from the front: turned aside, a body has its tail out beside it already, less so one that falls steeply.)
        let has = aside(t) - TURNS * turned(f);
        // (Over longer than a swing takes: one that swings wide would else be on the other side with each.)
        ease(&mut self.has, has, 2.2);
        let speed = self.hips.filter(|(was, _)| dt > 0.0 && was.distance(at) < 0.3).map_or(0.0, |(was, _)| { let go = at - was; go.x.hypot(go.z) / dt });
        ease(&mut self.walks, smooth((speed - 0.25) / 0.35), 0.35);
        // (One that is up shows over the hips, and who lies or leans far has it elsewhere.)
        let hangs = smooth((46.0 - t.lift) / 24.0) * smooth(((f.root.rot() * Vec3::Y).y - 0.5) / 0.3) * (1.0 - 0.6 * self.walks) * (1.0 - held);
        // (What swings toward the legs swings less far, so that it does not come between them.)
        let inward = ((self.has - has) * self.keeps).clamp(0.0, 40.0) * 0.8;
        let more = ((BESIDE - self.has * self.keeps).max(0.0) + inward) * self.keeps * hangs;
        if first {
            (self.aside, self.on) = (Eases { x: more, v: 0.0 }, Eases { x: self.keeps, v: 0.0 });
        } else {
            self.aside.toward(more, 4.0, dt);
            self.on.toward(self.keeps, 3.0, dt);
        }
        // (Straight behind the legs, as one that turns round has it for a moment, it goes over the gap between them and not through.)
        if !self.stays {
            let (sin, cos) = soon.to_radians().sin_cos();
            let x = (0.77 * self.on.x * cos - 0.64 * sin) / 0.42;
            let t = &mut f.pose.tail;
            t.lift += (46.0 - t.lift).max(0.0) * (1.0 - x * x).max(0.0);
        }
        hangs
    }

    /// Adds to the frame's tail what it does by itself in these `dt` seconds. `held`: 1 while a hand has it.
    pub fn step(&mut self, f: &mut Frame, held: f32, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        let said = f.pose.tail;
        let brisk = said.brisk.clamp(-1.0, 1.5);
        let free = (1.0 - said.still).clamp(0.0, 1.0);
        let alive = free * (1.0 - held);
        let (wide, pace) = (1.0 + 0.45 * brisk, (1.25 * brisk).exp2());
        self.now += dt;
        let uneven = 1.0 + 0.3 * (self.now * 0.61).sin() + 0.2 * (self.now * 0.37 + 1.0).sin();
        self.across = (self.across + 0.23 * pace * uneven * dt).fract();
        self.nods = (self.nods + 0.147 * pace * uneven * dt).fract();
        let count = self.count;
        let hash = |k: u32| crate::fx::hash(count, k, 41);
        if self.now > self.until {
            let (far, long) = (0.35 + 0.65 * hash(1), 4.5 + 5.0 * hash(2));
            self.to = -self.to.signum() * far;
            self.until = self.now + long / pace.max(0.6);
            self.count += 1;
        }
        self.side.toward(self.to, 1.7, dt);
        self.flick.0 += dt;
        if self.now > self.next_flick {
            self.flick = (0.0, if hash(3) < 0.5 { -1.0 } else { 1.0 });
            self.next_flick = self.now + (3.2 + 5.0 * hash(4)) / pace.max(0.5);
            self.count += 1;
        }

        // The hips go one way, its root the other; up in a fall, down on the way up.
        let (r, p) = (&f.root, &f.pose);
        let at = r.pos + r.rot() * p.hips;
        let turn = r.yaw + p.pelvis.yaw + 0.6 * p.pelvis.lean;
        let (mut right, mut up) = (0.0, 0.0);
        if let Some((was, had)) = self.hips.filter(|(was, _)| dt > 0.0 && was.distance(at) < 0.3) {
            let go = (at - was) / dt;
            self.rise += (go.y - self.rise) * (dt * 14.0).min(1.0);
            up = -17.0 * (self.rise / 1.4).tanh();
            let k = (dt * 0.9).min(1.0);
            // Its own speed, across the body, and how fast it turns.
            let across = (r.rot().inverse() * go).x;
            let turns = (turn - had) - 360.0 * ((turn - had) / 360.0).round();
            let v = (across * 34.0 + turns / dt * 0.10).clamp(-60.0, 60.0);
            self.mean.0 += (v - self.mean.0) * (dt * 9.0).min(1.0);
            self.mean.1 += (p.pelvis.lean + p.hips.x * 90.0 - self.mean.1) * k;
            right = -self.mean.0.clamp(-26.0, 26.0) - 0.7 * (p.pelvis.lean + p.hips.x * 90.0 - self.mean.1).clamp(-16.0, 16.0);
        }
        let hangs = self.beside(f, at, held, dt);
        self.hips = Some((at, turn));

        // That comes in at the root and runs down to the tip.
        let k = 1.0 - (-dt / LATE).exp();
        // (Beside the legs it goes out as far as it likes, and only a little back toward them.)
        let across = right * 0.26 + 6.0 * self.side.x * alive;
        let mut from = [up * 0.30, across * (1.0 - 0.85 * hangs * (-across.signum() * self.on.x).clamp(0.0, 1.0))];
        for part in &mut self.runs {
            for (x, to) in part.iter_mut().zip(from) {
                *x += (to - *x) * k;
            }
            from = *part;
        }
        let gone = self.flick.0 / 0.62;
        let flick = if gone < 1.0 { (gone * TAU * 0.75).sin() * (1.0 - gone) * smooth(gone * 5.0) } else { 0.0 };
        let sways = 0.75 + 0.25 * (self.now * 0.23 + 0.5).sin();
        let t = &mut f.pose.tail;
        t.side += self.aside.x;
        for (i, part) in t.parts.iter_mut().enumerate() {
            let s = i as f32 / (PARTS - 1) as f32;
            let grows = 0.35 + 0.65 * s;
            let across = ((self.across - 0.62 * s) * TAU).sin();
            let nods = ((self.nods - 0.48 * s) * TAU).sin();
            part[0] += self.runs[i][0] * free + 3.0 * nods * grows * wide * alive;
            part[1] += self.runs[i][1] * free + 6.6 * across * grows * wide * sways * alive;
            if i >= 5 {
                part[1] += 15.0 * flick * self.flick.1 * wide * alive;
                part[0] += 5.0 * flick * wide * alive;
            }
        }
    }
}

/// The shapes a tail takes, as what they change in one that hangs. A tail is a heavy rope: hanging is what it does, up is for a
/// reason. `to` is the side it is on, from -1 to the own left to 1 to the own right.
impl Tail {
    /// Down behind the legs, the tip a little up and to one side: at ease.
    pub fn hangs(to: f32) -> Self {
        Self::bends([0.0, 20.0 * to], [-2.0, 18.0 * to], [14.0, 62.0 * to])
    }
    /// Out and down behind the leg that carries nothing, and back at the tip: weight on one leg.
    pub fn low_s(to: f32) -> Self {
        Self { side: 16.0 * to, ..Self::bends([6.0, 30.0 * to], [0.0, -16.0 * to], [20.0, -88.0 * to]) }
    }
    /// Along the way it came, as a long wave: a run, a leap, a ride.
    pub fn trails(to: f32) -> Self {
        Self { lift: 26.0, side: 6.0 * to, ..Self::bends([-16.0, 8.0 * to], [18.0, 14.0 * to], [10.0, 34.0 * to]) }
    }
    /// Out to one side below the hip and round at the tip: against what the body does on the other.
    pub fn counter(to: f32) -> Self {
        Self { lift: 9.0, side: 24.0 * to, ..Self::bends([-2.0, 34.0 * to], [-14.0, 10.0 * to], [38.0, -84.0 * to]) }
    }
    /// Up in a round S whose tip folds over: joy, showing off. Not for less.
    pub fn raised(to: f32) -> Self {
        Self { lift: 44.0, side: 8.0 * to, ..Self::bends([34.0, 14.0 * to], [50.0, 10.0 * to], [-96.0, 46.0 * to]) }
    }
    /// Low and close to the leg, the tip round toward it: tired, wet, ashamed, cold.
    pub fn tucked(to: f32) -> Self {
        Self { lift: -6.0, side: 8.0 * to, ..Self::bends([-2.0, 18.0 * to], [-6.0, 24.0 * to], [-6.0, 76.0 * to]) }
    }
    /// Along what it sits on and down over the edge behind it, the tip round.
    pub fn over_edge(to: f32) -> Self {
        Self { lift: 26.0, side: 8.0 * to, ..Self::bends([-18.0, 10.0 * to], [-18.0, 12.0 * to], [26.0, 62.0 * to]) }
    }
    /// Round the feet, or round what it holds: low, and to the front on that side.
    pub fn wraps(to: f32) -> Self {
        Self { side: 34.0 * to, ..Self::bends([4.0, 44.0 * to], [4.0, 40.0 * to], [-8.0, 62.0 * to]) }
    }
    /// Stiff with fright, for a moment.
    pub fn puffed() -> Self {
        Self { lift: 36.0, still: 0.8, ..Self::bends([10.0, 0.0], [34.0, 0.0], [-38.0, 0.0]) }
    }
    /// A wag: the root leads, the tip comes a quarter behind. `turns` is where it is in it, `by` how far to each side, degrees in all.
    pub fn lash(turns: f32, by: f32) -> Self {
        let mut out = Self { side: 0.16 * by * (turns * TAU).sin(), ..Self::default() };
        for (i, p) in out.parts.iter_mut().enumerate() {
            let s = i as f32 / (PARTS - 1) as f32;
            p[1] = by * (0.075 + 0.075 * s) * ((turns - 0.05 - 0.30 * s) * TAU).sin();
        }
        out
    }
    /// A flick of the tip alone, `t` seconds after it began: to one side, over, and home.
    pub fn flick(t: f32, by: f32) -> Self {
        let mut out = Self::default();
        for (i, p) in out.parts.iter_mut().enumerate().skip(4) {
            let x = (t - 0.045 * (i - 4) as f32) / 0.55;
            if (0.0..1.0).contains(&x) {
                p[1] = by * 0.34 * (x * TAU).sin() * (1.0 - x);
            }
        }
        out
    }
    /// More bend toward the tip: so many degrees in all, hardly any at the base. (+ up, + own right.)
    pub fn tip(self, up: f32, right: f32) -> Self {
        // 0, 1, 4, 9 ... 49 parts of 140.
        self.spread(up, right, |i| (i * i) as f32 / 140.0)
    }
    /// An S: the first half bends so far one way, the second half as far back.
    pub fn ess(self, up: f32, right: f32) -> Self {
        // (The base itself is `lift`'s, the turn in the middle is soft.)
        const S: [f32; PARTS] = [0.16, 0.34, 0.34, 0.16, -0.16, -0.30, -0.32, -0.22];
        self.spread(up, right, |i| S[i])
    }
    fn spread(mut self, up: f32, right: f32, share: impl Fn(usize) -> f32) -> Self {
        for (i, p) in self.parts.iter_mut().enumerate() {
            p[0] += up * share(i);
            p[1] += right * share(i);
        }
        self
    }
    /// Its shape said as people see it: how much its first, its middle and its last third bend, degrees (up, toward the own right).
    pub fn bends(root: [f32; 2], middle: [f32; 2], tip: [f32; 2]) -> Self {
        // (Eight parts: three, two and three of them.)
        let third = |b: [f32; 2], n: f32| [b[0] / n, b[1] / n];
        let (r, m, t) = (third(root, 3.0), third(middle, 2.0), third(tip, 3.0));
        Self { parts: [r, r, r, m, m, t, t, t], ..Self::default() }
    }
    /// How awake it is by itself: -1 drowsy, 0 at ease, 1 excited.
    pub fn brisk(mut self, by: f32) -> Self {
        self.brisk += by;
        self
    }
    /// How little it does by itself: 1 nothing, it is then exactly the shape that is written.
    pub fn still(mut self, by: f32) -> Self {
        self.still += by;
        self
    }
    /// A blow that runs through it from root to tip, `t` seconds after it: out to one side (+ the own right), over and home.
    pub fn whip(t: f32, by: f32) -> Self {
        let mut out = Self::default();
        for (i, p) in out.parts.iter_mut().enumerate() {
            let x = (t - 0.055 * i as f32) / 0.62;
            if (0.0..1.0).contains(&x) {
                p[1] = by / PARTS as f32 * (x * TAU).sin() * (1.0 - x) * 1.6;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec3;

    fn up_of(at: &[Vec3]) -> Vec<f32> {
        let mut sum = 0.0;
        at_rest(at, 1.0).iter().map(|d| {
            sum += d;
            sum
        }).collect()
    }

    #[test]
    fn a_rod_hangs_like_a_tail_and_a_shaped_one_keeps_its_shape() {
        let rod: Vec<Vec3> = (0..9).map(|i| vec3(0.0, 1.0, -0.2 * i as f32)).collect();
        let ups = up_of(&rod);
        assert!(ups[0] < -15.0 && ups[4] < -40.0 && ups[8] > 0.0 && ups[5..].windows(2).all(|w| w[1] >= w[0] - 1e-3), "{ups:?}");
        // It ends over the ground, a longer one too.
        for long in [0.5, 0.9, 1.6, 2.2, 3.0] {
            let at: Vec<Vec3> = (0..11).map(|i| vec3(0.0, 1.0, -0.1 * long * i as f32)).collect();
            let low = up_of(&at)[..10].iter().fold((1.0f32, 1.0f32), |(y, low), u| { let y = y + 0.1 * long * u.to_radians().sin(); (y, low.min(y)) }).1;
            assert!(low > 0.05, "{long}: {low}");
        }
        // With few bones no joint of it is bent like a hook.
        let few: Vec<Vec3> = (0..7).map(|i| vec3(0.0, 1.0, -0.22 * i as f32)).collect();
        assert!(at_rest(&few, 1.0).iter().all(|d| d.abs() < 35.0), "{:?}", at_rest(&few, 1.0));
        // As many bones as there are: the same tail.
        let fine: Vec<Vec3> = (0..33).map(|i| vec3(0.0, 1.0, -0.05 * i as f32)).collect();
        assert!((up_of(&fine)[16] - ups[4]).abs() < 4.0);
        // A round one is left alone, and so is what is too short to say.
        let round: Vec<Vec3> = (0..9).map(|i| { let a = i as f32 * 0.35; vec3(0.0, 1.0 - 0.3 * a.sin(), -0.3 * (1.0 - a.cos())) }).collect();
        assert!(at_rest(&round, 1.0).iter().all(|d| d.abs() < 1e-3));
        assert_eq!(at_rest(&rod[..2], 1.0), [0.0; 2]);
        let stump: Vec<Vec3> = (0..4).map(|i| vec3(0.0, 1.0, -0.06 * i as f32)).collect();
        assert!(up_of(&stump).iter().all(|u| u.abs() < 12.0));
    }

    #[test]
    fn a_block_says_the_way_out() {
        let b = Block { mid: Vec3::Y, half: vec3(1.0, 0.2, 1.0), yaw: 30.0, round: 0.1 };
        let (d, way) = b.off(vec3(0.0, 1.1, 0.0));
        assert!((d + 0.1).abs() < 1e-3 && way.distance(Vec3::Y) < 1e-3, "{d} {way}");
        let (d, way) = b.off(vec3(0.0, 1.5, 0.0));
        assert!((d - 0.3).abs() < 1e-3 && way.distance(Vec3::Y) < 1e-3, "{d} {way}");
    }
}
