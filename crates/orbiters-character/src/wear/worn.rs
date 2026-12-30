//! The trackers on the person: which each is, how it sits on its bone, and where that puts the bone now. How it sits is told from a
//! moment at which they stood as people do: feet flat, toes ahead, hips under the head. Any better moment replaces it, until they
//! calibrate; then it is that one.
use super::body::{Body, HEAD, HIPS, leg, side};
use super::solve::{facing, wrap};
use super::space::{Line, Own, Space};
use super::who::{self, Alive, N, Someone};
use super::{Kept, KeptTracker, Known, LinedBy, Pose, Role, Seen, Tracked, What, Why};
use crate::anim::smooth;
use glam::{Quat, Vec2, Vec3};

pub const WAIST: usize = 0;
pub const CHEST: usize = 1;
pub const FEET: usize = 2;
pub const KNEES: usize = 4;
pub const ELBOWS: usize = 6;

/// A tracker lost for no longer than this is taken as if it were there, seconds.
const BLINKS: f32 = 1.5;
/// Its person has stood straight for this long with their trackers elsewhere, seconds.
const ELSEWHERE: f32 = 5.0;
/// A tracker of a calibration of before is where its part is: at most this cost ([`who::costs`]), for this long, seconds.
const FITS: f32 = 0.6 * who::NOBODY;
const PROVES: f32 = 0.3;
/// Whether the trackers still sit where they were calibrated is asked this often, seconds.
const ASKS: f32 = 0.2;
/// The driver follows the headset by steps no larger than this (metres, radians) from one picture to the next: where the trackers go is right,
/// and what is known of how they sit stays. Anything larger is another line-up.
const FOLLOWS: (f32, f32) = (0.01, 0.0175);
/// SteamVR has the trackers where the driver puts them so long after it was said at the latest, seconds, and then they are elsewhere at once.
const PUT: f32 = 0.06;
/// One that came later is taken for a part nobody has after so long where that is, seconds: the first if it has moved there, the second if it has stood
/// still all along; and for no more than this cost, the second again for one that has not moved.
const JOINS: (f32, f32) = (0.9, 1.8);
const NEAR: (f32, f32) = (4.0, 2.2);
/// A part is free once its own has not been on it for so long, seconds: a while after [`BLINKS`] where that is lost, or [`PROVES`] where it lies elsewhere.
const FREE: f32 = 0.4;
/// Until they stand in a way that tells how it sits on them it is waited for so much longer, seconds.
const STANDS: f32 = 0.6;
/// The one that part was calibrated for has it again once it went about on them, metres, for so long, seconds.
const ABOUT: f32 = 0.12;
const RETURNS: f32 = 0.7;
/// Nearer than this to a hand it is held, not worn, metres.
const IN_HAND: f32 = 0.13;
/// What has not moved for longer than this may have been put down there, seconds.
const LATELY: f32 = 10.0;
/// Where one that came later is, is told over so long, seconds: a step goes up and ahead and is down again.
const A_STEP: f32 = 0.5;
/// Farther than this from one frame to the next, metres and against the head, nobody moves: SteamVR has it somewhere else.
const NOWHERE: f32 = 0.6;
/// What is made of a tracker's place changes no faster than this unseen, metres and radians, and those a second: as fast as a space is eased.
const READ: ((f32, f32), (f32, f32)) = ((0.02, 0.6), (0.03, 1.0));

/// The body a moment ago, and what it was before any tracker had a say.
pub struct Now<'a> {
    pub body: &'a Body,
    pub head: Pose,
    pub eyes: f32,
    /// Which way head and hands say the body faces.
    pub yaw: f32,
    /// Elbows and upper arms, solved.
    pub elbows: [Vec3; 2],
    pub shoulders: [Vec3; 2],
    /// Their wrists, by the controllers that are there.
    pub hands: [Option<Vec3>; 2],
    pub speed: f32,
}

#[derive(Clone, Debug)]
struct One {
    id: u32,
    /// The same one for good, as far as anybody says.
    key: u64,
    system: u64,
    said: Option<Role>,
    /// In its own space, now or when it was last seen.
    own: Pose,
    seen: bool,
    /// Since it was last seen.
    lost: f32,
    alive: Alive,
    costs: [f32; N],
    /// For how long it has been where the part is that a calibration of before has it on ([`Worn::prove`]), seconds.
    fits: f32,
    /// How long it has been judged, seconds, and how often its space had hopped then.
    judged: f32,
    hopped: u32,
    role: Option<usize>,
    /// Where it was from the head when it was last seen, and how it went on then: in the play space, which both go along with.
    from_head: Vec3,
    went: Vec3,
    /// For how long yet the driver may be putting it elsewhere, seconds.
    put: f32,
    /// SteamVR has it somewhere else at once.
    hops: bool,
    /// Where it was when it last turned up, how far from there it has been, and how fast it goes, metres a second.
    came: Vec3,
    /// The lowest it was since, in its own space: a foot that stands.
    low: f32,
    about: f32,
    fast: f32,
    /// For which part it may be taken, and for how long that has been so ([`Worn::join`]).
    joins: (usize, f32),
    /// It was taken for its part later than the others, and how well its person stood for that, 0 to 1.
    joined: Option<f32>,
}

/// By what a tracker says where a part of the body is.
#[derive(Clone, Copy, Debug)]
struct Reading {
    key: u64,
    space: Pose,
    sits: Pose,
}
impl Reading {
    fn of(&self, own: Pose) -> Pose {
        self.space.of(own).of(self.sits)
    }
}

/// A moment to take the trackers' places from.
#[derive(Clone, Debug)]
struct Moment {
    /// 0 to 1: how likely they stood just so.
    good: f32,
    done: bool,
    /// One of before, taken up: nobody has said since that they wear the trackers.
    recalled: bool,
    /// How high the person's eyes were taken to be.
    eyes: f32,
    own: Vec<(u64, Then)>,
}
/// A tracker at its moment, in its own space, and the person around it. (One switched on later has a later one.)
#[derive(Clone, Copy, Debug)]
struct Then {
    own: Pose,
    /// The part it was on, once the person has calibrated: it is on that until they do again.
    role: Option<usize>,
    /// Another has that part since: this one was not there any more.
    rests: bool,
    /// Where it was in the room, and how often its space had leapt then: `own` says nothing in another space, nor on another day.
    room: Pose,
    leaps: u32,
    /// The person's eyes.
    view: Pose,
    yaw: f32,
    elbows: [Vec3; 2],
}

impl Then {
    fn part(&self) -> Option<usize> {
        self.role.filter(|_| !self.rests)
    }
    /// There it was on the person of that moment. A space that has it elsewhere is wrong now, and says nothing of how it sits on them: by one that was
    /// 1.2 m off the hips were that far behind their tracker, and over the head once its person leaned back (2026-12-30).
    fn on_them(&self, p: &Pose) -> bool {
        Vec2::new(p.at.x - self.view.at.x, p.at.z - self.view.at.z).length() < 0.75
    }
}

/// A part of the body as a tracker has it, all of it or nothing: a body half by its trackers and half by head and hands is neither's
/// ([`super::passing`] takes it from one to the other).
#[derive(Clone, Copy, Debug)]
pub struct Held {
    pub at: Pose,
    /// 0 nothing, 1 all.
    pub much: f32,
    /// Its tracker is back from being lost for a moment, in which it was only thought to be somewhere; or it is another one; or SteamVR has it
    /// somewhere else at once. However fast a tracker goes is no reason: that is its person.
    pub back: bool,
    /// Another thing is made of the same tracker's place than a moment ago: this is where it would be by that.
    pub was: Option<Pose>,
    /// For how long its tracker has said where it is without a break, seconds.
    there: f32,
    /// How often it was let go of lately.
    restless: f32,
}
impl Default for Held {
    fn default() -> Self {
        Self { at: Pose::HERE, much: 0.0, back: false, was: None, there: 0.0, restless: 0.0 }
    }
}
impl Held {
    /// It is told from something else than a moment ago, though a tracker had it then too.
    pub fn otherwise(&self) -> bool {
        self.back || self.was.is_some()
    }
    fn lets_go(&mut self) {
        (self.back, self.was) = (false, None);
        if self.much > 0.0 {
            (self.much, self.restless) = (0.0, self.restless + 1.0);
        }
        self.there = 0.0;
    }
    /// One that comes and goes is waited for, the more often it has the longer: a body that goes by it every other moment is worse than one that does
    /// not. The first time it is there again at once.
    fn waits(&self) -> f32 {
        if self.restless < 1.0 { 0.0 } else { (0.6 * self.restless.powi(2)).min(5.0) }
    }
}

/// From the play space there is now into the first: level, for both have the same ground.
#[derive(Clone, Copy, Debug)]
struct Level {
    yaw: f32,
    pose: Pose,
    back: Pose,
}
impl Default for Level {
    fn default() -> Self {
        Self { yaw: 0.0, pose: Pose::HERE, back: Pose::HERE }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Worn {
    all: Vec<One>,
    lines: Vec<Line>,
    look: f32,
    moment: Option<Moment>,
    /// Kept while calibrating, to go back to.
    before: Option<(Option<Moment>, Vec<(u64, Option<usize>)>)>,
    calibrating: bool,
    /// Calibrations of before that may be taken up.
    earlier: Vec<Kept>,
    /// The play space as it was first, and what takes a place in the one there is now into it: all of this is worked out in the first. While the person
    /// walks or turns by their stick, or drags the room, the ground goes under headset and trackers alike, and a second system's shift would be of
    /// ground that is gone (5 degrees and 4 m walked: 35 cm beside them).
    first: Option<Pose>,
    into: Level,
    /// The devices the driver has lined up, a bit each.
    lined: u64,
    /// How long the trackers have sat elsewhere than they were calibrated, and how often that ended it.
    elsewhere: f32,
    /// Since that was last asked, seconds.
    asked: f32,
    pub ended: u32,
    /// How often the person has calibrated.
    pub finished: u32,
    /// Why each that is on no part is not, as the person calibrates, and as they did.
    why: Vec<(u32, Why)>,
    held: [Held; N],
    /// By what each of those was told the last time.
    by: [Option<Reading>; N],
    /// Each part from the hips, for one whose tracker is lost; the hips from the head.
    from_hips: [Pose; N],
    /// For how long no tracker that is there has had each part, seconds; and how often one took a part back from another.
    without: [f32; N],
    returned: [f32; N],
}

impl Worn {
    fn space(&self, system: u64) -> Space {
        self.lines.iter().find(|l| l.system == system).map_or(Space::SAME, |l| l.now)
    }
    fn on(&self, role: usize) -> Option<&One> {
        self.all.iter().find(|o| o.role == Some(role))
    }

    fn someone(&self, n: &Now) -> Someone {
        let b = n.body;
        let tall = b.stood(HEAD).y;
        // Under the neck: the head's joint is a little ahead of the trunk.
        let ahead = b.stood(HEAD).z - b.stood(HIPS).z;
        let face = Vec2::new(n.yaw.sin(), n.yaw.cos());
        let arms = [0, 1].map(|k| n.elbows[k].lerp(n.shoulders[k], 0.3));
        Someone { eyes: n.eyes, middle: Vec2::new(n.head.at.x, n.head.at.z) - face * ahead, yaw: n.yaw, up: (n.head.at.y / tall).clamp(0.0, 1.1), arms }
    }

    /// Where the play space is now, which trackers the driver has lined up, and by what those have just been put elsewhere, in the play space there
    /// is now: what is known of where they were goes along.
    pub fn room(&mut self, ground: Option<Pose>, lined: u64, by: Option<Pose>) {
        if let Some(ground) = ground.filter(|g| g.at.is_finite() && g.turn.is_finite()) {
            let first = *self.first.get_or_insert(ground);
            let now = first.inverse().of(ground);
            let yaw = facing(now.turn);
            let pose = Pose::new(now.at.with_y(0.0), Quat::from_rotation_y(yaw));
            self.into = Level { yaw, pose, back: pose.inverse() };
        }
        let which = self.lined | lined;
        self.lined = lined;
        let Some(by) = by else { return };
        let by = self.into.pose.of(by).of(self.into.back);
        let goes = |id: u32| id < 64 && which & 1 << id != 0;
        // (Told at the trackers: a turn about a place far away is a long way there.)
        let mut far = 0.0_f32;
        for o in self.all.iter_mut().filter(|o| goes(o.id)) {
            let was = o.own;
            o.own = by.of(was);
            far = far.max(was.at.distance(o.own.at));
            let leaps = self.lines.iter().find(|l| l.system == o.system).map(|l| l.leaps);
            if let Some((_, t)) = self.moment.iter_mut().flat_map(|m| &mut m.own).find(|(key, t)| *key == o.key && Some(t.leaps) == leaps) {
                t.own = by.of(t.own);
            }
        }
        if far < FOLLOWS.0 && Quat::IDENTITY.angle_between(by.turn) < FOLLOWS.1 {
            return;
        }
        self.all.iter_mut().filter(|o| goes(o.id)).for_each(|o| o.put = PUT);
        for l in &mut self.lines {
            if self.all.iter().any(|o| o.system == l.system && goes(o.id)) {
                l.put_elsewhere();
            }
        }
    }

    /// The person in the first play space.
    fn inside<'a>(&self, n: &Now<'a>) -> Now<'a> {
        let to = |p: Vec3| self.into.pose.at + self.into.pose.turn * p;
        Now { body: n.body, head: self.into.pose.of(n.head), eyes: n.eyes, yaw: wrap(n.yaw + self.into.yaw), elbows: n.elbows.map(to), shoulders: n.shoulders.map(to), hands: n.hands.map(|h| h.map(to)), speed: n.speed }
    }

    /// What the trackers have of the body, in the play space there is now.
    pub fn held(&self) -> [Held; N] {
        self.held.map(|h| Held { at: self.into.back.of(h.at), was: h.was.map(|p| self.into.back.of(p)), ..h })
    }

    /// Goes on by a moment. Fills [`Self::held`].
    pub fn step(&mut self, seen: &[Seen], n: &Now, dt: f32) {
        let n = &self.inside(n);
        let system = seen.iter().find(|s| s.what == What::Head).map_or(0, |s| s.system);
        for o in &mut self.all {
            (o.seen, o.hops, o.put) = (false, false, (o.put - dt).max(0.0));
        }
        let head = self.into.back.of(n.head).at;
        for s in seen.iter().filter(|s| s.what == What::Tracker) {
            let key = if s.key != 0 { s.key } else { u64::from(s.id) + 1 };
            let i = self.all.iter().position(|o| o.id == s.id && o.system == s.system && o.key == key).unwrap_or_else(|| {
                // The number may have been another's; and this one may have had another.
                self.all.retain(|o| o.id != s.id && o.key != key);
                self.all.push(One {
                    id: s.id,
                    key,
                    system: s.system,
                    said: None,
                    own: Pose::HERE,
                    seen: false,
                    lost: 1e3,
                    alive: Alive::default(),
                    costs: [0.0; N],
                    fits: 0.0,
                    judged: 0.0,
                    hopped: 0,
                    role: None,
                    from_head: Vec3::ZERO,
                    went: Vec3::ZERO,
                    put: 0.0,
                    hops: false,
                    came: Vec3::ZERO,
                    low: 0.0,
                    about: 0.0,
                    fast: 0.0,
                    joins: (0, 0.0),
                    joined: None,
                });
                self.all.len() - 1
            });
            let o = &mut self.all[i];
            o.said = s.said;
            if let Some(p) = s.pose.filter(|p| p.at.is_finite() && p.turn.is_finite() && p.turn.length_squared() > 0.5) {
                let p = p.flipped();
                let went = p.at - head - o.from_head;
                if o.lost == 0.0 {
                    // (While the driver is putting it elsewhere, anything is that a leg does not do in one frame.)
                    o.hops = went.length() > NOWHERE || (o.put > 0.0 && went.distance(o.went) > 0.02 + 100.0 * dt * dt);
                }
                (o.from_head, o.went) = (p.at - head, if o.lost > 0.0 { Vec3::ZERO } else if o.hops { o.went } else { went });
                let p = self.into.pose.of(p);
                if o.lost > BLINKS {
                    (o.came, o.low, o.about, o.fast, o.judged) = (p.at, p.at.y, 0.0, 0.0, 0.0);
                } else if o.lost == 0.0 && dt > 0.0 && !o.hops {
                    o.fast += (p.at.distance(o.own.at) / dt - o.fast) * (1.0 - (-dt / 0.08).exp());
                }
                o.about = o.about.max(p.at.distance(o.came));
                // (A little up again with time: once it lay on the ground.)
                o.low = (o.low + 0.004 * dt).min(p.at.y);
                (o.own, o.seen) = (Pose::new(p.at, p.turn.normalize()), true);
                o.alive.see(p.at, n.head.at, dt);
            }
        }
        for o in &mut self.all {
            o.lost = if o.seen { 0.0 } else { o.lost + dt };
        }
        // (One SteamVR still has is asleep, however long.)
        self.all.retain(|o| o.lost < 60.0 || seen.iter().any(|s| s.id == o.id && s.what == What::Tracker));
        self.take_up();
        if self.all.is_empty() {
            self.held.iter_mut().for_each(Held::lets_go);
            return;
        }
        let someone = self.someone(n);
        let still = n.speed < 0.08;
        self.remember();
        self.line_up(system, &someone, n, still, dt);
        self.missing(dt);
        self.look += dt;
        if self.look > 0.1 {
            if self.calibrating {
                self.by_place(&someone);
            } else {
                self.who(&someone, self.look);
                self.join(system, &someone, n, self.look);
            }
            self.look = 0.0;
        }
        self.take(n, &someone);
        self.prove(system, &someone, dt);
        self.put(n, dt);
        self.holds(&someone, n, dt);
    }

    /// The person has calibrated, and it holds.
    fn done(&self) -> bool {
        !self.calibrating && self.moment.as_ref().is_some_and(|m| m.done)
    }
    /// The part this tracker was calibrated for.
    fn calibrated(&self, key: u64) -> Option<usize> {
        let m = self.moment.as_ref().filter(|m| m.done)?;
        m.own.iter().find(|o| o.0 == key)?.1.part()
    }

    /// One of the calibrations of before, for the trackers that are there.
    fn take_up(&mut self) {
        if self.calibrating || self.earlier.is_empty() || self.all.is_empty() {
            return;
        }
        let keys: Vec<u64> = self.all.iter().map(|o| o.key).collect();
        // (The first of those that know as many.)
        let Some(best) = self.earlier.iter().rev().max_by_key(|k| k.knows(&keys)).filter(|k| k.knows(&keys) > 0) else { return };
        // Another came since: a calibration that knows it too is the better one.
        let has = self.moment.as_ref().filter(|m| m.done).map_or(0, |m| m.own.iter().filter(|o| keys.contains(&o.0)).count());
        if best.knows(&keys) <= has {
            return;
        }
        let pose = |p: (Vec3, Quat)| Pose::new(p.0, p.1);
        let then = |t: &KeptTracker| {
            let room = pose(t.at);
            (t.key, Then { own: room, role: who::index(t.role), rests: false, room, leaps: u32::MAX, view: pose(t.view), yaw: t.yaw, elbows: t.elbows })
        };
        let mut own: Vec<(u64, Then)> = best.trackers.iter().map(then).collect();
        for (system, yaw, shift) in &best.spaces {
            let of = |key: u64| self.all.iter().any(|o| o.key == key && o.system == *system);
            unshift(&mut own, of, Space { yaw: *yaw, shift: *shift }, best.eyes);
        }
        self.moment = Some(Moment { good: 1.0, done: true, recalled: true, eyes: best.eyes, own });
        self.elsewhere = 0.0;
        self.pin();
    }

    pub fn recall(&mut self, kept: Vec<Kept>) {
        self.earlier = kept;
    }

    pub fn kept(&self) -> Option<Kept> {
        let m = self.moment.as_ref().filter(|m| m.done)?;
        let two = |p: Pose| (p.at, p.turn);
        let trackers = m.own.iter().filter_map(|(key, t)| {
            let role = who::ROLES[t.part()?];
            Some(KeptTracker { key: *key, role, at: two(self.was(*key, t)), view: two(t.view), yaw: t.yaw, elbows: t.elbows })
        });
        let spaces = self.lines.iter().filter(|l| l.sure()).map(|l| (l.system, l.space().yaw, l.space().shift));
        Some(Kept { eyes: m.eyes, trackers: trackers.collect(), spaces: spaces.collect() }).filter(|k| !k.trackers.is_empty())
    }

    /// Where the calibrated trackers were in the room, as well as their space has become known since: once the play space is set anew that is all
    /// there is to go by.
    fn remember(&mut self) {
        let Some(m) = self.moment.as_mut().filter(|m| m.done) else { return };
        for (key, t) in &mut m.own {
            let Some(o) = self.all.iter().find(|o| o.key == *key) else { continue };
            if let Some(l) = self.lines.iter().find(|l| l.system == o.system && l.leaps == t.leaps && l.good()) {
                t.room = Some(l.now.pose().of(t.own)).filter(|p| t.on_them(p)).unwrap_or(t.room);
            }
        }
    }

    /// Where a tracker was in the room at its moment: by its space as that is known now, or as it was.
    fn was(&self, key: u64, t: &Then) -> Pose {
        let line = self.all.iter().find(|o| o.key == key).and_then(|o| self.lines.iter().find(|l| l.system == o.system));
        line.filter(|l| l.leaps == t.leaps).map(|l| l.now.pose().of(t.own)).filter(|p| t.on_them(p)).unwrap_or(t.room)
    }

    /// Another system is lined up by how its person stood, until they have walked: half a turn wrong at times, and left and right with it. Once that
    /// is put right, whoever stood left of the other at the calibration is the left one.
    fn right_way_round(&mut self) {
        let Some(m) = self.moment.as_ref().filter(|m| m.done) else { return };
        let side = |r: usize| {
            let (key, t) = m.own.iter().find(|o| o.1.part() == Some(r))?;
            let o = self.all.iter().find(|o| o.key == *key)?;
            self.lines.iter().find(|l| l.system == o.system && !l.same && l.leaps == t.leaps)?;
            let from = self.was(*key, t).at - t.view.at;
            Some(from.x * t.yaw.cos() - from.z * t.yaw.sin())
        };
        let wrong = [FEET, KNEES, ELBOWS].map(|r| match (side(r), side(r + 1)) {
            (Some(l), Some(r)) => l > r + 0.02,
            (Some(l), None) => l > 0.04,
            (None, Some(r)) => r < -0.04,
            (None, None) => false,
        });
        let Some(m) = self.moment.as_mut() else { return };
        for (pair, _) in [FEET, KNEES, ELBOWS].into_iter().zip(wrong).filter(|(_, wrong)| *wrong) {
            for r in m.own.iter_mut().filter_map(|o| o.1.role.as_mut()).filter(|r| **r == pair || **r == pair + 1) {
                *r = 2 * pair + 1 - *r;
            }
        }
    }

    /// Each on the part it was calibrated for, and no other on that.
    fn pin(&mut self) {
        self.right_way_round();
        let Some(m) = self.moment.as_ref().filter(|m| m.done) else { return };
        for o in &mut self.all {
            let mine = m.own.iter().find(|t| t.0 == o.key).and_then(|t| t.1.part());
            if mine.is_some() || o.role.is_some_and(|r| m.own.iter().any(|t| t.1.part() == Some(r))) {
                o.role = mine;
            }
        }
    }

    /// Who is who as the person calibrates: by where each is now, whatever it was before.
    fn by_place(&mut self, s: &Someone) {
        self.why.clear();
        let mut at = vec![];
        for (i, o) in self.all.iter().enumerate() {
            // (One that blinks out as they pull the triggers is there all the same.)
            if o.lost > BLINKS {
                self.why.push((o.id, Why::Lost));
            } else {
                at.push((i, who::costs_now(self.space(o.system).at(o.own.at), s, o.said, &o.alive)));
            }
        }
        let costs: Vec<[f32; N]> = at.iter().map(|a| a.1).collect();
        let (new, _) = who::assign(&costs);
        self.all.iter_mut().for_each(|o| o.role = None);
        for ((i, c), r) in at.into_iter().zip(new) {
            self.all[i].role = r;
            if r.is_none() {
                let least = c.iter().copied().fold(f32::INFINITY, f32::min);
                let o = &self.all[i];
                let line = self.lines.iter().find(|l| l.system == o.system);
                let why = if line.is_some_and(|l| !l.ready()) {
                    Why::Apart
                } else if least < who::NOBODY * 0.8 {
                    Why::Taken
                } else if least.is_infinite() {
                    Why::Far
                } else {
                    Why::Nowhere
                };
                self.why.push((o.id, why));
            }
        }
    }

    /// Whether the trackers still sit where they were calibrated: a person who stands straight has them where those parts are. For some seconds of
    /// that only, and only by what is plain: somebody who lies down, or stands on one leg, has moved no tracker.
    fn holds(&mut self, s: &Someone, n: &Now, dt: f32) {
        if !self.done() {
            self.elsewhere = 0.0;
            return;
        }
        if s.up < 0.93 || n.speed > 0.15 {
            return;
        }
        self.asked += dt;
        if self.asked < ASKS {
            return;
        }
        let dt = std::mem::take(&mut self.asked);
        let mut s = *s;
        if self.held[WAIST].much >= 1.0 {
            s.yaw = facing(self.held[WAIST].at.turn);
        }
        let there: Vec<(usize, Vec3)> = self
            .all
            .iter()
            .filter(|o| o.seen && o.alive.lies(true, true) < 0.5 && self.lines.iter().any(|l| l.system == o.system && l.good()))
            .filter_map(|o| Some((self.calibrated(o.key)?, self.space(o.system).at(o.own.at))))
            .collect();
        // Among the parts they were on: would they be right the other way round?
        let costs: Vec<[f32; N]> = there
            .iter()
            .map(|(_, p)| {
                let c = who::costs(*p, &s);
                std::array::from_fn(|r| if there.iter().any(|t| t.0 == r) { c[r].min(30.0) } else { f32::INFINITY })
            })
            .collect();
        let now: f32 = costs.iter().zip(&there).map(|(c, t)| c[t.0]).sum();
        let (other, _) = who::assign(&costs);
        let best: f32 = other.iter().zip(&costs).map(|(r, c)| r.map_or(30.0, |r| c[r])).sum();
        // One that sits on the same part another way round has the part lie on its side.
        let on = |r: usize| there.iter().any(|t| t.0 == r) && self.held[r].much >= 1.0;
        let level = |r: usize| (self.held[r].at.turn * Vec3::Y).y > 0.45;
        let tilted = (on(WAIST) && !level(WAIST)) || (on(FEET) && on(FEET + 1) && !level(FEET) && !level(FEET + 1));
        self.elsewhere = if now > best + 2.5 || tilted { self.elsewhere + dt } else { (self.elsewhere - 2.0 * dt).max(0.0) };
        if self.elsewhere > ELSEWHERE {
            (self.moment, self.elsewhere) = (None, 0.0);
            self.earlier.clear();
            self.why.clear();
            self.all.iter_mut().for_each(|o| (o.role, o.judged, o.joined) = (None, 0.0, None));
            self.ended += 1;
        }
    }

    fn line_up(&mut self, system: u64, s: &Someone, n: &Now, still: bool, dt: f32) {
        self.lines.retain(|l| self.all.iter().any(|o| o.system == l.system));
        for o in &self.all {
            if self.lines.iter().all(|l| l.system != o.system) {
                self.lines.push(Line::new(o.system));
            }
        }
        let calibrated: Vec<Option<usize>> = self.all.iter().map(|o| self.calibrated(o.key)).collect();
        self.as_lined_up(system, s);
        for l in &mut self.lines {
            if l.system == system {
                l.home();
            }
            let mut waist = None;
            let mut on = vec![];
            let mut lined = true;
            for (o, is) in self.all.iter().zip(&calibrated).filter(|(o, is)| o.seen && o.system == l.system && (o.said != Some(Role::Other) || is.is_some())) {
                // (What lies somewhere while the person moves says nothing of where they are.)
                if is.is_none() && o.alive.lies(o.role.is_none_or(|r| r == FEET || r == FEET + 1), o.role.is_some()) > 0.5 {
                    continue;
                }
                lined &= o.id < 64 && self.lined & 1 << o.id != 0;
                if o.role == Some(WAIST) || (waist.is_none() && o.role == Some(CHEST)) {
                    waist = Some(on.len());
                }
                on.push(Own { id: o.id, pose: o.own, said: o.said.and_then(who::index), is: *is, alive: o.alive, known: o.said.is_some() || o.role.is_some() });
            }
            l.step(&on, s, n.head.at, waist, still, lined, dt);
        }
    }

    /// Another system that was lined up at the calibration taken up, and whose trackers are where that has them: they need not walk about first.
    fn as_lined_up(&mut self, home: u64, s: &Someone) {
        if s.up < 0.5 || !self.done() || self.earlier.is_empty() {
            return;
        }
        let keys: Vec<u64> = self.all.iter().map(|o| o.key).collect();
        let Some(kept) = self.earlier.iter().rev().max_by_key(|k| k.knows(&keys)) else { return };
        for (system, yaw, shift) in &kept.spaces {
            let Some(i) = self.lines.iter().position(|l| l.system == *system && l.system != home && l.leaps == 0 && !l.same && !l.sure()) else { continue };
            let space = Space { yaw: *yaw, shift: *shift };
            let fits: Vec<f32> = self
                .all
                .iter()
                .filter(|o| o.seen && o.system == *system)
                .filter_map(|o| Some(who::costs(space.at(o.own.at), s)[self.calibrated(o.key)?]))
                .collect();
            // Of one tracker alone half the ways round would do. (Somebody who sits is told less surely.)
            let most = if s.up > 0.9 { 0.35 } else { 0.25 };
            if fits.len() > 1 && fits.iter().sum::<f32>() / (fits.len() as f32) < most * who::NOBODY {
                self.lines[i] = Line::known(*system, space);
            }
        }
    }

    /// Who is who, over the last seconds rather than this moment.
    fn who(&mut self, s: &Someone, dt: f32) {
        if self.done() {
            // Calibrated: each stays on its part, whatever it does since. Who came later is told by [`Self::join`].
            self.pin();
            return;
        }
        // Whoever is not upright is told apart badly: what was known stays.
        let clear = smooth((s.up - 0.55) / 0.35);
        let mut at = vec![];
        for i in 0..self.all.len() {
            let Some((ready, hops)) = self.lines.iter().find(|l| l.system == self.all[i].system).map(|l| (l.ready(), l.hops)) else { continue };
            let space = self.space(self.all[i].system);
            let o = &mut self.all[i];
            if !o.seen || !ready || o.said == Some(Role::Other) {
                if o.said == Some(Role::Other) {
                    o.role = None;
                }
                continue;
            }
            let said = o.said.and_then(who::index);
            let known = said.is_some() || o.role.is_some();
            let mut c = who::costs(space.at(o.own.at), s);
            c.iter_mut().enumerate().for_each(|(r, c)| {
                let foot = r == FEET || r == FEET + 1;
                *c = c.min(30.0);
                if let Some(said) = said {
                    // SteamVR's word is a hint: it is often of another day.
                    *c = if r == said { *c * 0.6 } else { *c + 1.5 };
                }
                // What lies still is on nobody; a trunk that never moved is not one yet.
                *c += 30.0 * o.alive.lies(foot, known);
                if !foot && !o.alive.moved && said.is_none() {
                    *c += 6.0;
                }
            });
            if o.hopped != hops {
                // Left and right may have been told the wrong way round.
                (o.hopped, o.judged, o.role) = (hops, 0.0, None);
            }
            // What lies still is let go at once.
            if o.role.is_some_and(|r| o.alive.lies(r == FEET || r == FEET + 1, true) > 0.5) {
                (o.judged, o.role) = (0.0, None);
            }
            // Somebody with a leg in the air is not somebody else: the longer it has been so, the longer it takes to change.
            let begin = o.judged == 0.0;
            o.judged += dt * clear.max(0.05);
            let k = (dt * clear / o.judged.clamp(0.8, 8.0)).min(1.0);
            for (was, c) in o.costs.iter_mut().zip(c) {
                *was = if begin { c } else { *was + (c - *was) * k };
            }
            at.push(i);
        }
        if at.is_empty() {
            return;
        }
        let costs: Vec<[f32; N]> = at.iter().map(|i| self.all[*i].costs).collect();
        let (new, all) = who::assign(&costs);
        // (Every way is charged alike for being odd.)
        // As they are now: another way has to be plainly better.
        let was: f32 = at.iter().zip(&costs).map(|(i, c)| self.all[*i].role.map_or(who::NOBODY, |r| c[r])).sum();
        let first = at.iter().all(|i| self.all[*i].role.is_none());
        if first || all < was - 2.5 {
            for (i, r) in at.into_iter().zip(new) {
                // One that is lost keeps its part until another has it.
                if let Some(r) = r {
                    self.all.iter_mut().filter(|o| o.role == Some(r)).for_each(|o| o.role = None);
                }
                self.all[i].role = r;
            }
        }
    }

    fn known_then(&self, key: u64) -> bool {
        self.moment.as_ref().is_some_and(|m| m.own.iter().any(|o| o.0 == key))
    }

    fn take(&mut self, n: &Now, s: &Someone) {
        // (Calibrated, one that came later is put beside the others by [`Self::join`].)
        if self.calibrating || self.done() {
            return;
        }
        if self.all.iter().all(|o| o.role.is_none() || !o.seen) {
            return;
        }
        // Straight, level, still, head and hands of one mind about where ahead is, both feet down.
        let mut good = straight(n, s) * (1.0 - 0.8 * smooth(n.speed / 0.35));
        for k in 0..2 {
            if let Some(o) = self.on(FEET + k) {
                let y = self.space(o.system).at(o.own.at).y;
                good *= 1.0 - 0.9 * smooth((y - 0.13) / 0.08);
            }
        }
        let good = good.max(0.02);
        // One that came later has to be taken now, whatever the rest is.
        let new = self.all.iter().any(|o| o.role.is_some() && o.seen && !self.known_then(o.key));
        // (One of somebody thought to be of another height is worth nothing.)
        let was = self.moment.as_ref().map_or(0.0, |m| if (m.eyes / n.eyes - 1.0).abs() > 0.012 { 0.0 } else { m.good });
        if self.moment.is_none() || good > was + 0.04 {
            let m = self.now(n, good, false);
            self.moment = Some(m);
        } else if new && good > 0.3 {
            // It is put beside the others as it sits on them now: the moment's own body is where they say it is.
            self.moment = Some(self.now(n, good, false));
        } else if new {
            // They walk: as each foot stands for a moment.
            let late: Vec<(u64, Then)> = self
                .all
                .iter()
                .filter(|o| o.seen && !self.known_then(o.key) && o.role.is_some_and(|r| self.tells(o, r, n, s) > 0.5))
                .map(|o| (o.key, self.then(o, n, n.yaw)))
                .collect();
            self.moment.iter_mut().for_each(|m| m.own.extend(&late));
        }
    }

    fn now(&self, n: &Now, good: f32, done: bool) -> Moment {
        // (Of one on no part this moment says nothing: it may lie on a desk yet.)
        let there = |o: &&One| o.role.is_some() && if done { o.lost <= BLINKS } else { o.seen };
        Moment { good, done, recalled: false, eyes: n.eyes, own: self.all.iter().filter(there).map(|o| (o.key, self.then(o, n, n.yaw))).collect() }
    }
    /// How a tracker is on them now, who face that way.
    fn then(&self, o: &One, n: &Now, yaw: f32) -> Then {
        let line = self.lines.iter().find(|l| l.system == o.system);
        let (room, leaps) = line.map_or((o.own, 0), |l| (l.now.pose().of(o.own), l.leaps));
        Then { own: o.own, role: o.role, rests: false, room, leaps, view: Pose::new(n.head.at + n.head.turn * n.body.view, n.head.turn), yaw, elbows: n.elbows }
    }

    /// Whether the part a tracker has is without one all the same: that is gone, was taken off, or is not where the calibration of another day has it.
    fn is_there(&self, o: &One) -> bool {
        o.lost <= BLINKS && self.worn(o) && o.alive.lies(true, true) < 0.5
    }
    fn missing(&mut self, dt: f32) {
        let there: [bool; N] = std::array::from_fn(|r| self.on(r).is_some_and(|o| self.is_there(o)));
        for ((w, r), there) in self.without.iter_mut().zip(&mut self.returned).zip(there) {
            *w = if there { 0.0 } else { *w + dt };
            *r = (*r - dt / 30.0).max(0.0);
        }
    }

    /// One that turned up later, or was put on them since, where they are calibrated: it has the part that no tracker has, if that is where it is and
    /// it goes along with them. (The left foot's would not connect, its person put another on, and that was nobody's until they calibrated: the part
    /// was the old one's for good. 2026-12-30.) Whose part it was has it again once it is worn again; who has a good one keeps it.
    fn join(&mut self, home: u64, s: &Someone, n: &Now, dt: f32) {
        if !self.done() {
            return;
        }
        self.leaves();
        // Where the person is, better than by their head alone.
        let mut s = *s;
        let hips = self.held[WAIST];
        if hips.much >= 1.0 && self.on(WAIST).is_some_and(|o| o.seen && o.joined.is_none_or(|g| g > 0.6)) {
            (s.middle, s.yaw) = (Vec2::new(hips.at.at.x, hips.at.at.z), facing(hips.at.turn));
        }
        let feet = [FEET, FEET + 1].map(|r| self.on(r).filter(|o| o.seen && self.is_there(o)).map(|o| self.space(o.system).at(o.own.at)));
        let had = |r: usize| self.moment.iter().flat_map(|m| &m.own).any(|t| t.1.role == Some(r));
        let (mut at, mut felt) = (vec![], vec![]);
        for (i, o) in self.all.iter().enumerate() {
            if self.calibrated(o.key).is_some() || !self.placed(o, home) {
                continue;
            }
            let p = self.space(o.system).at(o.own.at);
            let mut c = who::costs_now(p, &s, o.said, &o.alive);
            let mut costs = o.costs;
            let held = n.hands.iter().flatten().any(|h| h.distance(p) < IN_HAND);
            for (r, c) in c.iter_mut().enumerate() {
                let foot = r == FEET || r == FEET + 1;
                if foot && let Some(other) = feet[FEET + 1 - r] {
                    // No longer a step than legs go, and not on the same foot.
                    let (far, k) = (Vec2::new(p.x - other.x, p.z - other.z).length(), s.eyes / 1.6);
                    *c += who::NOBODY * (smooth((far - 0.75 * k) / (0.2 * k)) + smooth((0.09 - p.distance(other)) / 0.03));
                }
                // (A foot stands: it may be on one that has not gone anywhere yet. Anything else on somebody is never quite still.)
                // (A camera or a keyboard, as SteamVR has it: only for what was one's before.)
                let other = o.said == Some(Role::Other) && !had(r);
                let now = if held || other { 30.0 } else { c.min(30.0) };
                *c = if o.judged == 0.0 { now } else { o.costs[r] + (now - o.costs[r]) * (dt / A_STEP).min(1.0) };
                costs[r] = *c;
                if *c > if o.alive.moved && o.alive.still < LATELY { NEAR.0 } else if foot { NEAR.1 } else { 0.0 } {
                    *c = f32::INFINITY;
                }
            }
            at.push((i, c));
            felt.push((i, costs));
        }
        for (i, costs) in felt {
            let o = &mut self.all[i];
            (o.costs, o.judged) = (costs, o.judged + dt);
        }
        self.comes_back(&at, dt);
        at.retain(|a| self.calibrated(self.all[a.0].key).is_none());
        for (_, c) in &mut at {
            c.iter_mut().zip(self.without).filter(|(_, w)| *w <= FREE).for_each(|(c, _)| *c = f32::INFINITY);
        }
        let (new, _) = who::assign(&at.iter().map(|a| a.1).collect::<Vec<_>>());
        for ((i, _), r) in at.iter().zip(&new) {
            let joins = &mut self.all[*i].joins;
            match r {
                Some(r) if joins.0 == *r => joins.1 += dt,
                Some(r) => *joins = (*r, dt),
                None => joins.1 = (joins.1 - 2.0 * dt).max(0.0),
            }
        }
        for (i, r) in at.iter().zip(new).filter_map(|((i, _), r)| Some((*i, r?))) {
            let o = &self.all[i];
            let long = if o.alive.moved { JOINS.0 } else { JOINS.1 };
            let good = self.tells(o, r, n, &s);
            if o.joins.1 >= long && (good > 0.5 || o.joins.1 >= long + STANDS) {
                self.has(i, r, good, n, s.yaw);
            }
        }
        // How it sits on them is told again as they stand better.
        for i in 0..self.all.len() {
            let o = &self.all[i];
            let (Some(r), Some(was)) = (o.role, o.joined) else { continue };
            let good = self.tells(o, r, n, &s);
            if o.seen && was < 0.9 && good > was + 0.12 && self.placed(o, home) {
                self.has(i, r, good, n, s.yaw);
            }
        }
    }

    /// It is there and where that is in the room is known.
    fn placed(&self, o: &One, home: u64) -> bool {
        let lined = o.id < 64 && self.lined & 1 << o.id != 0;
        // (One alone is drawn to the person by its own place: [`Self::prove`].)
        let alone = self.all.iter().filter(|x| x.seen && x.system == o.system).count() < 2;
        o.seen && self.lines.iter().find(|l| l.system == o.system).is_some_and(|l| l.good() && (o.system == home || lined || !alone || l.proven()))
    }

    /// How well it tells now how it sits on this part, 0 to 1.
    fn tells(&self, o: &One, r: usize, n: &Now, s: &Someone) -> f32 {
        if r == FEET || r == FEET + 1 {
            // A foot that stands is flat, whatever the rest of them does. (On an ankle it is higher than on toes: it is as low as it gets.)
            let y = self.space(o.system).at(o.own.at).y;
            return (1.0 - smooth((y - 0.24) / 0.10)) * (1.0 - smooth((o.own.at.y - o.low - 0.015) / 0.03)) * (1.0 - 0.9 * smooth((o.fast - 0.05) / 0.35)) * (1.0 - 0.3 * smooth(n.speed / 0.35)) * (0.4 + 0.6 * smooth((s.up - 0.5) / 0.3));
        }
        straight(n, s) * (1.0 - 0.4 * smooth(n.speed / 0.6))
    }

    /// This one has that part from now on.
    fn has(&mut self, i: usize, r: usize, good: f32, n: &Now, yaw: f32) {
        self.all.iter_mut().filter(|o| o.role == Some(r)).for_each(|o| o.role = None);
        let o = &mut self.all[i];
        (o.role, o.joined, o.fits, o.joins) = (Some(r), Some(good), PROVES, (r, 0.0));
        let then = self.then(&self.all[i], n, yaw);
        let key = self.all[i].key;
        let Some(m) = &mut self.moment else { return };
        m.own.retain(|t| t.0 != key);
        m.own.iter_mut().filter(|t| t.1.role == Some(r)).for_each(|t| t.1.rests = true);
        m.own.push((key, then));
    }

    /// One that was taken later and is left lying, or is gone, was not theirs, or is not any more.
    fn leaves(&mut self) {
        let gone: Vec<u64> = self.all.iter().filter(|o| o.joined.is_some() && o.role.is_some_and(|r| o.alive.lies(r == FEET || r == FEET + 1, true) > 0.5)).map(|o| o.key).collect();
        for key in gone {
            self.lets_go_of(key);
        }
    }
    fn lets_go_of(&mut self, key: u64) {
        let Some(o) = self.all.iter_mut().find(|o| o.key == key) else { return };
        let Some(r) = o.role.take() else { return };
        (o.joined, o.joins) = (None, (r, 0.0));
        let Some(m) = &mut self.moment else { return };
        m.own.retain(|t| t.0 != key);
        // Whose part it was before, whether that is there or not.
        if let Some(t) = m.own.iter_mut().rev().find(|t| t.1.role == Some(r)) {
            t.1.rests = false;
        }
        self.pin();
    }

    /// Those whose part another has since: they have it again as it was, where they are worn again.
    fn comes_back(&mut self, at: &[(usize, [f32; N])], dt: f32) {
        for (i, c) in at {
            let key = self.all[*i].key;
            let Some(r) = self.moment.as_ref().and_then(|m| m.own.iter().find(|t| t.0 == key && t.1.rests)?.1.role) else { continue };
            // (Beside a good one, only what goes about with them: it may be lying where they changed the two.)
            let good = self.without[r] <= FREE;
            let o = &mut self.all[*i];
            let fits = c[r].is_finite() && (!good || o.about > ABOUT);
            o.fits = if fits { o.fits + dt } else { 0.0 };
            // (Two that take turns at going out are not to have their person's foot take turns.)
            if o.fits < if good { RETURNS * (1.0 + 4.0 * self.returned[r]) } else { PROVES } {
                continue;
            }
            self.returned[r] += 1.0;
            let has = self.on(r).map(|o| o.key);
            if let Some(m) = &mut self.moment {
                m.own.retain(|t| Some(t.0) != has);
                m.own.iter_mut().filter(|t| t.1.role == Some(r)).for_each(|t| t.1.rests = t.0 != key);
            }
            for o in self.all.iter_mut().filter(|o| Some(o.key) == has) {
                (o.role, o.joined, o.joins) = (None, None, (r, 0.0));
            }
            self.all[*i].role = Some(r);
        }
    }

    /// Where the bone of each part was at that moment, by how people stand.
    fn stood(&self, all: &Moment, m: &Then, b: &Body, role: usize, there: Pose) -> Pose {
        let up = Quat::from_rotation_y(m.yaw);
        // (By the avatar's size now: it may have been worn too large or too small then.)
        let trunk = b.stood(HEAD) - b.stood(HIPS);
        let mut hips = Pose::new(m.view.at - m.view.turn * b.view - up * trunk, up);
        if let Some(mid) = self.on(WAIST).and_then(|w| {
            let then = &all.own.iter().find(|o| o.0 == w.key).filter(|o| o.1.view == m.view)?.1;
            let (there, mid) = (self.was(w.key, then), self.lines.iter().find(|l| l.system == w.system)?.middle()?);
            Some(there.at + there.turn * mid)
        }) {
            (hips.at.x, hips.at.z) = (mid.x, mid.z);
        }
        let foot = |k: usize, p: Vec3| {
            // Under its tracker, which sits on the foot before the ankle.
            let turn = up * Quat::from_rotation_y(side(k) * 0.12);
            let back = turn * Vec3::Z * (0.055 / 0.94 * b.unit);
            Pose::new(Vec3::new(p.x - back.x, b.stood(leg(k) + 2).y, p.z - back.z), turn)
        };
        match role {
            WAIST => hips,
            CHEST => Pose::new(there.at, up),
            FEET..KNEES => foot(role - FEET, there.at),
            KNEES..ELBOWS => {
                // On the leg between this hip and this foot.
                let i = role - KNEES;
                let l = leg(i);
                let hip = hips.at + up * b.off[l];
                let ankle = self
                    .on(FEET + i)
                    .and_then(|f| Some(foot(i, self.was(f.key, &all.own.iter().find(|o| o.0 == f.key && o.1.view == m.view)?.1).at).at))
                    .unwrap_or(hips.at + up * (b.stood(l + 2) - b.stood(HIPS)));
                let (l1, l2) = (b.long(l + 1), b.long(l + 2));
                let v = ankle - hip;
                let d = v.length().clamp(0.3 * (l1 + l2), 0.9995 * (l1 + l2));
                let dir = v.normalize_or(-Vec3::Y);
                let ahead = up * Vec3::Z;
                let along = (l1 * l1 - l2 * l2 + d * d) / (2.0 * d);
                Pose::new(hip + dir * along + (ahead - dir * dir.dot(ahead)).normalize_or(ahead) * (l1 * l1 - along * along).max(0.0).sqrt(), up)
            }
            _ => Pose::new(m.elbows[role - ELBOWS], up),
        }
    }

    /// A calibration of before is of trackers that were worn then: today one of them may lie on a desk, and one alone was taken for a foot 82 cm beside its
    /// person (2026-12-30). Each is on its part once it has been where that is for a moment. One alone of a tracking system that nobody has lined up is
    /// drawn to the person by their own place, so that says nothing before they have walked with it.
    fn prove(&mut self, home: u64, s: &Someone, dt: f32) {
        if !self.moment.as_ref().is_some_and(|m| m.done && m.recalled) {
            return;
        }
        for i in 0..self.all.len() {
            let o = &self.all[i];
            let Some(role) = self.calibrated(o.key).filter(|_| o.seen && o.fits < PROVES) else { continue };
            let lined = o.id < 64 && self.lined & 1 << o.id != 0;
            let alone = self.all.iter().filter(|x| x.seen && x.system == o.system).count() < 2;
            let there = self.lines.iter().find(|l| l.system == o.system).is_some_and(|l| l.good() && (o.system == home || lined || !alone || l.proven()));
            let fits = there && who::costs(self.space(o.system).at(o.own.at), s)[role] < FITS;
            self.all[i].fits = if fits { o.fits + dt } else { 0.0 };
        }
    }

    /// It is taken for its part: there is no doubt that it is worn.
    fn worn(&self, o: &One) -> bool {
        o.fits >= PROVES || !self.moment.as_ref().is_some_and(|m| m.done && m.recalled && m.own.iter().any(|t| t.0 == o.key))
    }

    /// Where the trackers put the body now.
    fn put(&mut self, n: &Now, dt: f32) {
        let mut at: [Option<(Pose, bool)>; N] = [None; N];
        let mut by = [None; N];
        let mut otherwise = [(false, None); N];
        if let Some(m) = &self.moment {
            for o in &self.all {
                let (Some(role), Some((_, then))) = (o.role, m.own.iter().find(|x| x.0 == o.key)) else { continue };
                let Some(line) = self.lines.iter().find(|l| l.system == o.system) else { continue };
                let space = line.now.pose();
                let there = self.was(o.key, then);
                let sits = there.inverse().of(self.stood(m, then, n.body, role, there));
                // (One that was taken off and lies there: its part rests, and it is on it again once it moves with them.)
                let off = m.done && o.alive.lies(role == FEET || role == FEET + 1, true) > 0.5;
                if line.good() && !off && self.worn(o) {
                    let reads = Reading { key: o.key, space, sits };
                    let there = reads.of(o.own);
                    at[role] = Some((there, o.seen));
                    by[role] = Some(reads);
                    let was = self.by[role].filter(|b| b.key == o.key);
                    let was = was.map(|b| b.of(o.own)).filter(|p| p.at.distance(there.at) > READ.0.0 + READ.0.1 * dt || p.turn.angle_between(there.turn) > READ.1.0 + READ.1.1 * dt);
                    otherwise[role] = (o.hops || self.by[role].is_some_and(|b| b.key != o.key), was);
                }
            }
        }
        self.by = by;
        let above = Pose::new(n.head.at, Quat::from_rotation_y(n.yaw));
        let hips = at[WAIST].filter(|a| a.1).map(|a| a.0);
        if let Some(hips) = hips {
            self.from_hips[WAIST] = above.inverse().of(hips);
        }
        for (r, a) in at.into_iter().enumerate() {
            let lately = self.on(r).is_some_and(|o| o.lost < 0.4);
            let h = &mut self.held[r];
            h.restless = (h.restless - dt / 10.0).max(0.0);
            let (another, was) = otherwise[r];
            let held = h.much > 0.0 && a.is_some_and(|a| a.1);
            h.back = held && (h.there == 0.0 || another);
            h.was = was.filter(|_| held && !h.back);
            match a {
                Some((p, true)) => {
                    h.there += dt;
                    h.at = p;
                    if h.there >= h.waits() {
                        h.much = 1.0;
                    }
                    if let Some(hips) = hips.filter(|_| r != WAIST) {
                        self.from_hips[r] = hips.inverse().of(p);
                    }
                }
                Some((_, false)) if lately => {
                    // Lost for a moment: it goes with the hips, and those with the head.
                    h.there = 0.0;
                    if r == WAIST {
                        h.at = above.of(self.from_hips[r]);
                    } else if let Some(hips) = hips {
                        h.at = hips.of(self.from_hips[r]);
                    }
                }
                _ => h.lets_go(),
            }
        }
    }

    pub fn known(&self) -> Known {
        if self.calibrating {
            return Known::Calibrating;
        }
        let any = self.all.iter().any(|o| o.role.is_some());
        match &self.moment {
            Some(m) if any && m.done => Known::Done,
            Some(m) if any => {
                let lined = self.lines.iter().map(|l| l.sure).fold(1.0, f32::min);
                Known::Rough { sure: (m.good * lined).clamp(0.0, 1.0) }
            }
            _ => Known::None,
        }
    }

    pub fn list(&self, out: &mut Vec<Tracked>) {
        out.clear();
        out.extend(self.all.iter().filter(|o| o.seen || o.lost < 1e3).map(|o| Tracked {
            id: o.id,
            role: o.role.filter(|_| self.worn(o)).map(|r| who::ROLES[r]),
            why: if o.role.is_some() { (!self.worn(o)).then_some(Why::Far) } else { self.why.iter().find(|w| w.0 == o.id).map(|w| w.1) },
            seen: o.lost <= BLINKS,
            at: self.into.back.of(self.space(o.system).pose().of(o.own)),
            part: None,
        }));
    }

    pub fn second(&self, out: &mut Vec<(LinedBy, u32)>) {
        out.clear();
        out.extend(self.lines.iter().filter_map(|l| Some((l.by()?, l.moves))));
    }

    /// Calibrated, and a few steps would put it right still: a waist or a chest of another tracking system, by which walking tells.
    pub fn wants_steps(&self) -> bool {
        let trunk = [WAIST, CHEST].into_iter().find_map(|r| self.on(r)).filter(|o| o.seen);
        self.done() && trunk.and_then(|o| self.lines.iter().find(|l| l.system == o.system)).is_some_and(|l| l.wants_steps())
    }

    /// How many SteamVR has that were not tracked since it is worn: nobody knows where they are.
    pub fn away(&self) -> usize {
        self.all.iter().filter(|o| o.lost >= 1e3).count()
    }

    pub fn calibrating(&self) -> bool {
        self.calibrating
    }
    pub fn start(&mut self) {
        if !self.calibrating {
            self.before = Some((self.moment.clone(), self.all.iter().map(|o| (o.key, o.role)).collect()));
            self.calibrating = true;
            // (Who is who is told at once.)
            self.look = 1.0;
        }
    }
    pub fn finish(&mut self, n: &Now) {
        if self.calibrating {
            let n = &self.inside(n);
            // As they stand now, not as they did a tenth of a second ago.
            self.by_place(&self.someone(n));
            self.moment = Some(self.now(n, 1.0, true));
            (self.calibrating, self.before, self.elsewhere) = (false, None, 0.0);
            self.finished += 1;
            self.all.iter_mut().for_each(|o| o.joined = None);
            // This one is what holds from now on.
            self.earlier.clear();
        }
    }
    pub fn cancel(&mut self) {
        if let Some((moment, roles)) = self.before.take() {
            self.moment = moment;
            for o in &mut self.all {
                if let Some((_, r)) = roles.iter().find(|r| r.0 == o.key) {
                    o.role = *r;
                }
            }
        }
        self.calibrating = false;
        self.why.clear();
    }
}

/// How straight and level they stand, head and hands of one mind about where ahead is.
fn straight(n: &Now, s: &Someone) -> f32 {
    let look = (n.head.turn * Vec3::Z).y.abs();
    let turned = wrap(facing(n.head.turn) - n.yaw).abs();
    smooth((s.up - 0.90) / 0.085) * (1.0 - 0.7 * smooth((look - 0.2) / 0.5)) * (1.0 - 0.6 * smooth((turned - 0.12) / 0.5))
}

/// A calibration of before 2026-12-30 may have trackers that the driver had lined up drawn beside where SteamVR had them, by a space that was the
/// avatar's own mistake. Where they fit the person plainly better without it, they were there.
fn unshift(own: &mut [(u64, Then)], of: impl Fn(u64) -> bool, by: Space, eyes: f32) {
    let back = by.pose().inverse();
    let cost = |t: &Then, at: Vec3| {
        // (Under the neck, as near as is known without a body.)
        let ahead = Vec2::new(t.yaw.sin(), t.yaw.cos()) * 0.09 * eyes / 1.6;
        let s = Someone { eyes, middle: Vec2::new(t.view.at.x, t.view.at.z) - ahead, yaw: t.yaw, up: (t.view.at.y / eyes).clamp(0.0, 1.1), arms: t.elbows };
        t.role.map_or(0.0, |r| who::costs(at, &s)[r].min(30.0))
    };
    let (mut with, mut without, mut n) = (0.0, 0.0, 0.0);
    for (_, t) in own.iter().filter(|t| of(t.0)) {
        with += cost(t, t.room.at);
        without += cost(t, back.of(t.room).at);
        n += 1.0;
    }
    if n > 0.0 && without + 1.5 * n < with {
        for (_, t) in own.iter_mut().filter(|t| of(t.0)) {
            t.room = back.of(t.room);
            t.own = t.room;
        }
    }
}
