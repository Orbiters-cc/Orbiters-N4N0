//! From one way of telling where the body is to another: by trackers, by head and hands, by a tracking system that has just been lined up. Each is
//! worked out whole, and the body goes from where it was to there in a moment: the trunk joint by joint, each foot through the room (one that stands
//! stays where it is), arms and legs after those. However often it changes, and whatever asks for it, it goes on from where it is.
use super::Pose;
use super::body::{Body, HEAD, HIPS, Joints};
use crate::anim::smooth;
use glam::{Quat, Vec3};

/// So long it takes, seconds.
const LONG: f32 = 0.30;
/// And no foot is brought from one place to another faster than this, metres a second: the knee of a leg that is nearly straight goes faster yet.
const STEPS: f32 = 2.2;
/// And no knee bends faster than this meanwhile, radians a second.
const BENDS: f32 = 9.0;
/// What is guessed from head and hands goes on from where it was by itself. No joint so guessed comes to turn otherwise than it did faster than this,
/// radians a second in a second, and what a frame is out by: whatever does is somewhere else altogether, and is passed over. And no foot to go
/// otherwise, metres.
///
/// Never what a tracker has: a kick, and every uneven frame of somebody who goes by their stick, was taken for a tracker told from something else, once
/// more with each frame, and the leg came after when it was slow again (2026-12-30).
const BRISK: f32 = 600.0;
const LOOSE: f32 = 0.12;
const KICKS: f32 = 400.0;
const SLIPS: f32 = 0.08;
/// Between two of a tracked trunk's joints that is less: nobody's back does it, and no stick turns the one against the other. (Somebody far back in a
/// chair, whose trackers' place is put right just then: the spine goes to its other side.)
const BRISK_INSIDE: f32 = 150.0;

/// How much of what was in between is left, 1 to 0.
#[derive(Clone, Copy, Debug, Default)]
struct Left(f32);
impl Left {
    fn on(&mut self, dt: f32, long: f32) {
        self.0 = (self.0 - dt / long).max(0.0);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Trunk {
    begun: bool,
    /// How each joint was asked to be turned against the one it hangs from, how it was drawn, and by how much it went on the last time.
    asked: [Quat; HEAD],
    drawn: [Quat; HEAD],
    went: [Quat; HEAD],
    /// The hips from the head, as asked, and by how much that went on.
    low: (Vec3, Vec3),
    /// How much longer than itself the way to it is.
    stretch: [Vec3; HEAD],
    /// What was between the two as it began.
    turn: [Quat; HEAD],
    far: [Vec3; HEAD],
    left: Left,
}
impl Default for Trunk {
    fn default() -> Self {
        let (q, v) = ([Quat::IDENTITY; HEAD], [Vec3::ZERO; HEAD]);
        Self { begun: false, asked: q, drawn: q, went: q, low: (Vec3::ZERO, Vec3::ZERO), stretch: v, turn: q, far: v, left: Left(0.0) }
    }
}

impl Trunk {
    /// Takes the trunk as it is asked for in `j` and puts it where it is drawn. `other`: it is told from something else than the last time;
    /// `tracked`: a tracker has it. The head is where it is.
    pub fn over(&mut self, b: &Body, j: &mut Joints, (other, tracked): (bool, bool), dt: f32) {
        let all = || (HIPS..HEAD).filter(|i| b.has(*i));
        let mut asked = self.asked;
        let mut far = [Vec3::ZERO; HEAD];
        for i in all() {
            let p = b.parent[i];
            if i == HIPS {
                asked[i] = j.turn[i];
            } else {
                asked[i] = (j.turn[p].inverse() * j.turn[i]).normalize();
                far[i] = j.turn[p].inverse() * (j.at[i] - j.at[p]) - b.off[i];
            }
        }
        let most = LOOSE + BRISK * dt * dt;
        let low = j.at[HIPS] - j.at[HEAD];
        let slips = low.distance(self.low.0 + self.low.1) > SLIPS + KICKS * dt * dt;
        let most = if tracked { LOOSE + BRISK_INSIDE * dt * dt } else { most };
        let leapt = (slips && !tracked) || all().any(|i| (i != HIPS || !tracked) && asked[i].angle_between((self.went[i] * self.asked[i]).normalize()) > most);
        if self.begun && (other || leapt) {
            for i in all() {
                let q = (self.drawn[i] * asked[i].inverse()).normalize();
                self.turn[i] = if q.w < 0.0 { -q } else { q };
                self.far[i] = self.stretch[i] - far[i];
                self.went[i] = Quat::IDENTITY;
            }
            (self.left, self.low) = (Left(1.0), (low, Vec3::ZERO));
        } else {
            self.low = (low, if self.begun { low - self.low.0 } else { Vec3::ZERO });
            for i in all().filter(|_| self.begun) {
                self.went[i] = (asked[i] * self.asked[i].inverse()).normalize();
            }
            self.left.on(dt, LONG);
        }
        (self.begun, self.asked, self.drawn, self.stretch) = (true, asked, asked, far);
        if self.left.0 <= 0.0 {
            return;
        }
        let k = smooth(self.left.0);
        let last = b.parent[HEAD];
        let head = j.at[HEAD];
        let neck = j.turn[last].inverse() * (head - j.at[last]);
        for i in all() {
            self.drawn[i] = (Quat::IDENTITY.slerp(self.turn[i], k) * asked[i]).normalize();
            self.stretch[i] = far[i] + self.far[i] * k;
            if i == HIPS {
                j.turn[i] = self.drawn[i];
            } else {
                let p = b.parent[i];
                j.at[i] = j.at[p] + j.turn[p] * (b.off[i] + self.stretch[i]);
                j.turn[i] = j.turn[p] * self.drawn[i];
            }
        }
        let by = head - (j.at[last] + j.turn[last] * neck);
        all().for_each(|i| j.at[i] += by);
    }
    /// It is where it is asked for.
    pub fn is_there(&self) -> bool {
        self.left.0 <= 0.0
    }
}

/// A foot, in the room: the ankle, and how far the toes stay behind.
#[derive(Clone, Copy, Debug, Default)]
pub struct Foot {
    begun: bool,
    asked: (Pose, f32),
    drawn: (Pose, f32),
    went: Vec3,
    /// What was between the two as it began.
    far: Vec3,
    turn: Quat,
    toes: f32,
    left: Left,
}
impl Foot {
    /// `was`: where what it was told from until now would have it at this moment, where that is known: it goes on with its tracker meanwhile.
    pub fn over(&mut self, asked: (Pose, f32), was: Option<Pose>, (other, tracked): (bool, bool), dt: f32) -> (Pose, f32) {
        let went = asked.0.at - self.asked.0.at;
        let leapt = !tracked && went.distance(self.went) > SLIPS + KICKS * dt * dt;
        if self.begun && (other || leapt) {
            let was = was.unwrap_or(self.asked.0);
            let q = (self.drawn.0.turn * self.asked.0.turn.inverse() * was.turn * asked.0.turn.inverse()).normalize();
            self.far = self.drawn.0.at - self.asked.0.at + was.at - asked.0.at;
            (self.turn, self.toes) = (if q.w < 0.0 { -q } else { q }, self.drawn.1 - asked.1);
            (self.left, self.went) = (Left(1.0), Vec3::ZERO);
        } else {
            self.went = if self.begun { went } else { Vec3::ZERO };
            // (Halfway it goes half as fast again as on the whole.)
            self.left.on(dt, LONG.max(1.5 * self.far.length() / STEPS));
        }
        (self.begun, self.asked, self.drawn) = (true, asked, asked);
        if self.left.0 > 0.0 {
            let k = smooth(self.left.0);
            let turn = (Quat::IDENTITY.slerp(self.turn, k) * asked.0.turn).normalize();
            self.drawn = (Pose::new(asked.0.at + self.far * k, turn), asked.1 + self.toes * k);
        }
        self.drawn
    }
    pub fn is_there(&self) -> bool {
        self.left.0 <= 0.0
    }
    /// By how much what it is told from went on, in the room.
    pub fn went(&self) -> Vec3 {
        self.went
    }
}

/// How far a knee is bent, that it does not snap: the last millimetres of a leg that is nearly straight are a large part of its bend, and hips and foot
/// brought to their places at once take those in a frame. The foot gives way by them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Knee {
    bend: Option<f32>,
    /// Hip and ankle as they were asked for.
    was: (Vec3, Vec3),
    /// It is held back.
    late: bool,
}
impl Knee {
    /// Where the foot goes that is asked for at `end`, of a leg from `from` with bones so long, both from the head. `free`: a tracker has it and
    /// nothing is on its way any more, so it bends as that says, once it is there. `kick`: by how much its tracker went on, from the head: that much it
    /// does at once in any case.
    pub fn over(&mut self, from: Vec3, end: Vec3, (l1, l2): (f32, f32), free: bool, kick: Vec3, dt: f32) -> Vec3 {
        let bent = |way: Vec3| ((l1 * l1 + l2 * l2 - way.length_squared()) / (2.0 * l1 * l2)).clamp(-1.0, 1.0).acos();
        let way = end - from;
        let asked = bent(way);
        let was = self.bend.filter(|_| !free || self.late).unwrap_or(asked);
        let kicks = (bent(self.was.1 + kick - self.was.0) - bent(self.was.1 - self.was.0)).abs();
        let most = BENDS * dt + kicks;
        let now = was + (asked - was).clamp(-most, most);
        self.was = (from, end);
        (self.bend, self.late) = (Some(now), now != asked);
        if now == asked {
            return end;
        }
        from + way.normalize_or(-Vec3::Y) * (l1 * l1 + l2 * l2 - 2.0 * l1 * l2 * now.cos()).max(0.0).sqrt()
    }
}

/// An elbow or a knee a tracker has, and how much of that counts. One told from something else goes there from where it was.
#[derive(Clone, Copy, Debug, Default)]
pub struct Middle {
    at: Vec3,
    much: f32,
    far: Vec3,
    left: Left,
}
impl Middle {
    pub fn over(&mut self, seen: Option<Vec3>, other: bool, begun: bool, dt: f32) -> (Vec3, f32) {
        match seen {
            Some(p) => {
                if self.much == 0.0 {
                    self.left = Left(0.0);
                } else if other {
                    (self.far, self.left) = (self.at - p, Left(1.0));
                } else {
                    self.left.on(dt, LONG);
                }
                (self.at, self.much) = (p + self.far * smooth(self.left.0), if begun { (self.much + dt / 0.35).min(1.0) } else { 1.0 });
            }
            None => self.much = (self.much - dt / 0.35).max(0.0),
        }
        (self.at, smooth(self.much))
    }
}
