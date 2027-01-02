//! The avatar worn in SteamVR, as VRChat wears it: from where the headset, the controllers and any trackers are to the pose of
//! every bone. Arithmetic only: no SteamVR, no graphics card, no clock of its own.
//!
//! What comes in is as OpenVR gives it: the STANDING space, metres, right-handed, -Z ahead. Everything that comes out
//! ([`Wearer::skeleton`], [`Wearer::palette`], [`Wearer::eyes`], [`Wearer::calibration`]) is the same space with Z turned
//! round, as Unity has it (left-handed, +Z ahead): [`Pose::flipped`] takes one to the other, either way.
pub(crate) mod body;
mod face;
mod hands;
mod passing;
mod solve;
mod space;
mod stand;
mod who;
mod worn;

use crate::anim::smooth;
use crate::physbone::PhysBoneChain;
use crate::pose::Fingers;
use crate::rig::{Rig, Shaped};
use crate::skeleton::Skeleton;
use body::{Body, Joints};
pub use face::FaceTold;
use glam::{Mat4, Quat, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use solve::{ArmMemory, Limb};
use stand::Stand;
use std::sync::Arc;
use worn::{Held, Worn};

/// A place and a turn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub at: Vec3,
    pub turn: Quat,
}

impl Pose {
    pub const HERE: Self = Self { at: Vec3::ZERO, turn: Quat::IDENTITY };
    pub fn new(at: Vec3, turn: Quat) -> Self {
        Self { at, turn }
    }
    /// From OpenVR's space to Unity's, or back.
    pub fn flipped(self) -> Self {
        let q = self.turn;
        Self { at: Vec3::new(self.at.x, self.at.y, -self.at.z), turn: Quat::from_xyzw(-q.x, -q.y, q.z, q.w) }
    }
    /// What `inner` on this is in the room.
    pub fn of(self, inner: Self) -> Self {
        Self { at: self.at + self.turn * inner.at, turn: (self.turn * inner.turn).normalize() }
    }
    pub fn inverse(self) -> Self {
        let q = self.turn.inverse();
        Self { at: q * -self.at, turn: q }
    }
    pub fn toward(self, to: Self, t: f32) -> Self {
        Self { at: self.at.lerp(to.at, t), turn: self.turn.slerp(to.turn, t).normalize() }
    }
}

/// Which part of the body a tracker is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Role {
    Waist,
    Chest,
    FootL,
    FootR,
    KneeL,
    KneeR,
    /// Elbow, upper arm or shoulder: SteamVR has a name for each, VRChat takes them as one.
    ElbowL,
    ElbowR,
    /// SteamVR says it is none of the body's (a camera, a keyboard, held in the hand): it is never taken.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    Head,
    HandL,
    HandR,
    Tracker,
}

/// One tracked thing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    /// Its own for as long as it is there: SteamVR's device index.
    pub id: u32,
    /// Its own for good (a hash of its serial number): a calibration is known by it again. 0: not known, and then `id` is all there is.
    pub key: u64,
    pub what: What,
    /// The tracking system it belongs to: the same number for all of one system (a hash of SteamVR's name of it).
    pub system: u64,
    /// `mDeviceToAbsoluteTracking`; none while it is not tracked.
    pub pose: Option<Pose>,
    /// What SteamVR's tracker roles say of it; none where nothing was chosen there.
    pub said: Option<Role>,
}

/// What a hand does on its controller. All 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HandInput {
    /// Thumb, index, middle, ring, little: 0 straight, 1 closed. From SteamVR's skeletal input where the controller feels fingers
    /// itself; none for one that only has buttons, whose fingers follow what is pressed and touched.
    pub curls: Option<[f32; 5]>,
    pub trigger: f32,
    pub grip: f32,
    pub trigger_touched: bool,
    /// The thumb rests on a button, the stick or the pad.
    pub thumb_touched: bool,
    /// SteamVR's wrist bone (`eBone_Wrist`) from the controller's own pose, as its skeletal input gives it. Without it: where SteamVR's
    /// own hands have it.
    pub wrist: Option<Pose>,
}

pub struct Input<'a> {
    pub seen: &'a [Seen],
    /// Left, right.
    pub hands: [HandInput; 2],
    /// Seconds since the last one.
    pub dt: f32,
}

/// What the avatar is made as large as the person by. VRChat's own setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Measure {
    #[default]
    Height,
    Arms,
}

/// What of the spine gives way when the avatar's is not as long as the person's. VRChat's own setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lock {
    /// The view stays at the eyes and the hips give way. (Also what VRChat's "hip" becomes here: this body is seen from
    /// inside, and a head beside the real one would show its neck.)
    #[default]
    Head,
    /// Both stay, and the spine stretches.
    Both,
}

/// About the person, as VRChat knows them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct How {
    /// Their height, metres (VRChat's `PlayerHeight`); none: told from how high the headset gets.
    pub height: Option<f32>,
    pub measure: Measure,
    pub lock: Lock,
}

/// How far the trackers are known.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Known {
    /// No tracker is on the body, or not yet known to be.
    #[default]
    None,
    /// Told from how a body stands and moves; `sure` 0 to 1.
    Rough { sure: f32 },
    /// The person is calibrating: the avatar stands straight under their head.
    Calibrating,
    /// Calibrated by the person.
    Done,
}

/// A tracker, for whoever draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tracked {
    pub id: u32,
    /// None: it is not on the body, or not yet known to be.
    pub role: Option<Role>,
    /// Then why, from when the person calibrates on.
    pub why: Option<Why>,
    /// It is tracked now.
    pub seen: bool,
    /// Where it is on the person, its system lined up with the headset's. Unity's space.
    pub at: Pose,
    /// Where the avatar has the part of the body it is taken for, in the same space.
    pub part: Option<Vec3>,
}

/// Why a tracker is on no part of the body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    /// It is not tracked: off, asleep, or out of sight.
    Lost,
    /// It is farther from the person than any part of theirs.
    Far,
    /// No part of a body is there.
    Nowhere,
    /// Another tracker is on the part that is there.
    Taken,
    /// Its tracking system is not lined up with the headset's yet.
    Apart,
}

/// By what a tracking system that is not the headset's is lined up with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinedBy {
    /// Nothing yet.
    Nobody,
    /// The driver (Virtual Desktop), and its trackers are on the person so.
    Driver,
    /// The avatar itself, though the driver says it has: its trackers were nowhere near the person so.
    NotDriver,
    /// A calibration of before.
    Before,
    /// The avatar itself, by how the person stands and moves.
    Itself,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Calibration {
    pub known: Known,
    /// Each tracking system that is not the headset's, and how often it had to be put somewhere else at once since it is there.
    pub second: Vec<(LinedBy, u32)>,
    /// All there are, those that are not tracked now where they were last.
    pub trackers: Vec<Tracked>,
    /// And those SteamVR has that were not tracked yet: nobody knows where.
    pub away: usize,
    /// The trackers sit elsewhere than when they were calibrated, so that was let go of: how often that has been.
    pub ended: u32,
    /// How often the person has calibrated since the avatar is worn.
    pub finished: u32,
    /// Calibrated, but the trackers are of another tracking system than the headset and nobody has walked yet: until then left may be right, and the
    /// feet are some centimetres off. (Standing, a body turned right round has its trackers in the same places.)
    pub wants_steps: bool,
}

/// A calibration by the person, to take up again: by the same avatar or another, today or later ([`Wearer::kept`], [`Wearer::recall`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// How high the person's eyes were taken to be, metres.
    pub eyes: f32,
    pub trackers: Vec<KeptTracker>,
    /// The tracking systems that are not the headset's, and how each was turned and shifted against it.
    pub spaces: Vec<(u64, f32, Vec3)>,
}

/// One tracker as it was then, and the person round it. Only how the two were to each other counts, not where in the room.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeptTracker {
    pub key: u64,
    pub role: Role,
    at: (Vec3, Quat),
    view: (Vec3, Quat),
    yaw: f32,
    elbows: [Vec3; 2],
}

impl Kept {
    /// How many of these trackers it knows.
    pub fn knows(&self, keys: &[u64]) -> usize {
        self.trackers.iter().filter(|t| keys.contains(&t.key)).count()
    }

    /// Every place in it is one: it comes from a file.
    pub fn sound(&self) -> bool {
        let pose = |p: &(Vec3, Quat)| p.0.is_finite() && p.0.length() < 100.0 && p.1.is_normalized();
        self.trackers.iter().all(|t| pose(&t.at) && pose(&t.view) && t.yaw.is_finite() && t.elbows.iter().all(|e| e.is_finite())) && self.spaces.iter().all(|s| s.1.is_finite() && s.2.is_finite())
    }

    /// The farthest any tracker is from where the other one has it on the person, metres; none where they are not of the same trackers.
    pub fn off(&self, other: &Self) -> Option<f32> {
        let on = |t: &KeptTracker| t.view.1.inverse() * (t.at.0 - t.view.0);
        let same = |t: &KeptTracker| other.trackers.iter().find(|o| (o.key, o.role) == (t.key, t.role)).map(|o| on(t).distance(on(o)));
        if self.trackers.len() != other.trackers.len() || self.spaces.len() != other.spaces.len() {
            return None;
        }
        self.trackers.iter().map(same).try_fold(0.0f32, |a, d| Some(a.max(d?)))
    }
}

/// Whether a tracked point is taken for a part of the body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    Yes,
    No,
    /// It is where it was last seen.
    Lost,
}

/// A tracked point of the person's. Unity's space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub at: Vec3,
    /// Where the avatar has the part it is for.
    pub part: Option<Vec3>,
    pub how: Taken,
    /// The headset: nobody sees their own but in a mirror.
    pub head: bool,
    /// Only its outline is drawn, and nothing to its part.
    pub outline: bool,
}

/// The avatar on the person.
pub struct Wearer {
    rig: Arc<Rig>,
    skel: Skeleton,
    chains: Vec<PhysBoneChain>,
    binds: Vec<(usize, Mat4)>,
    /// Which of `binds` hang from the head.
    on_head: Vec<bool>,
    how: How,
    body: Body,
    joints: Joints,
    stand: Stand,
    /// From one way of telling where trunk and legs are to another, and which parts trackers had last.
    passing: passing::Trunk,
    feet: [passing::Foot; 2],
    by: [bool; who::N],
    elbows: [passing::Middle; 2],
    knees: [passing::Middle; 2],
    bends: [passing::Knee; 2],
    /// Where the head's joint was.
    head_was: Vec3,
    /// The person's eyes above the ground as they stand straight, metres, and whether that was seen.
    tall: Tall,
    arms: [ArmMemory; 2],
    /// Where each hand was, and how much of it counts: one that is lost comes to hang.
    hands: [(Pose, f32); 2],
    fingers: [Fingers; 2],
    view: Pose,
    begun: bool,
    worn: Worn,
    /// Both triggers have been let go since calibrating began: the next pull is meant.
    armed: bool,
    /// Finish at the next step.
    asked: bool,
    living: face::Living,
    told: Option<FaceTold>,
    calibration: Calibration,
    shaped: Vec<Shaped>,
}

/// How high the eyes of someone this tall are.
const EYES: f32 = 0.936;
/// Shoulder to palm, of someone this tall: VRChat's `--custom-arm-ratio` goes to the fingertips, the palm is this far.
const ARM: f32 = 0.382;

/// The person's height, told from the headset.
#[derive(Clone, Copy, Debug)]
struct Tall {
    eyes: f32,
    /// A height it has stayed at, and for how long.
    at: f32,
    long: f32,
    seen: bool,
}

impl Tall {
    fn new(how: &How) -> Self {
        Self { eyes: how.height.filter(|h| (0.8..2.6).contains(h)).unwrap_or(1.70) * EYES, at: 0.0, long: 0.0, seen: false }
    }
    /// The highest the head stays at is how high it is when the person stands straight.
    fn see(&mut self, how: &How, y: f32, dt: f32) {
        if (y - self.at).abs() > 0.012 {
            (self.at, self.long) = (y, 0.0);
            return;
        }
        self.long += dt;
        if self.long < 0.8 || !(0.9..2.4).contains(&y) {
            return;
        }
        let near = how.height.is_some() || self.seen || y > 1.25;
        let least = if how.height.is_some() || self.seen { self.eyes } else { 0.0 };
        // What VRChat was told decides, and this puts right what it is off by.
        let most = how.height.map_or(2.4, |h| h * EYES * 1.08);
        let close = how.height.is_none_or(|h| y > h * EYES * 0.95);
        if near && close && y > least && y < most {
            (self.eyes, self.seen) = (y, true);
        } else if !self.seen && close && how.height.is_some() && y < self.eyes {
            (self.eyes, self.seen) = (y, true);
        }
    }
}

impl Wearer {
    /// `skel` and `chains` are the [`crate::player::Player`]'s, `binds` its bones for the skin ([`crate::mesh::Model::binds`]).
    pub fn new(rig: Arc<Rig>, skel: Skeleton, chains: Vec<PhysBoneChain>, binds: Vec<(usize, Mat4)>, how: How) -> Self {
        let mut skel = skel;
        skel.reset_pose();
        skel.update_world();
        let head = rig.head_bone();
        let on_head = binds.iter().map(|(b, _)| skel.under(*b, head)).collect();
        let body = Body::new(&rig, &skel);
        Self {
            rig,
            skel,
            chains,
            binds,
            on_head,
            how,
            body,
            joints: Joints::default(),
            stand: Stand::default(),
            passing: passing::Trunk::default(),
            head_was: Vec3::ZERO,
            feet: Default::default(),
            by: [false; who::N],
            elbows: Default::default(),
            knees: Default::default(),
            bends: Default::default(),
            tall: Tall::new(&how),
            arms: Default::default(),
            hands: [(Pose::HERE, 0.0); 2],
            fingers: [Fingers::RELAXED; 2],
            view: Pose::HERE,
            begun: false,
            worn: Worn::default(),
            armed: false,
            asked: false,
            living: face::Living::default(),
            told: None,
            calibration: Calibration::default(),
            shaped: vec![],
        }
    }

    fn scale(&self) -> f32 {
        let eyes = self.tall.eyes / self.body.own_eyes.max(1e-3);
        match self.how.measure {
            Measure::Height => eyes,
            Measure::Arms => self.how.height.map_or(self.tall.eyes / EYES, |h| h) * ARM / self.body.own_arm.max(1e-3),
        }
    }

    /// Goes on to this moment. Once a frame.
    pub fn step(&mut self, i: &Input) {
        let dt = if i.dt.is_finite() { i.dt.clamp(0.0, 0.25) } else { 0.0 };
        let of = |w: What| i.seen.iter().find(|s| s.what == w).and_then(|s| s.pose).filter(|p| p.at.is_finite() && p.turn.length_squared() > 0.5);
        let Some(head) = of(What::Head).map(Pose::flipped).or(self.begun.then_some(self.view)) else { return };
        self.view = head;
        self.tall.see(&self.how, head.at.y, dt);
        let to = self.scale();
        let size = if self.begun { self.body.scale + (to - self.body.scale) * (1.0 - (-dt / 0.25).exp()) } else { to };
        self.body.resize(&self.rig, size);
        let b = &self.body;
        let joint = Pose::new(head.at - head.turn * b.view, head.turn);

        let mut wrists = [None; 2];
        for (k, w) in [What::HandL, What::HandR].into_iter().enumerate() {
            let there = of(w).map(|p| hands::wrist(k, p.flipped(), &i.hands[k]));
            let (at, held) = &mut self.hands[k];
            match there {
                Some(p) => {
                    *held = if self.begun { (*held + dt / 0.25).min(1.0) } else { 1.0 };
                    *at = p;
                    wrists[k] = Some(p.at);
                }
                None => *held = (*held - dt / 0.5).max(0.0),
            }
            hands::follow(&mut self.fingers[k], &if there.is_some() { hands::fingers(&i.hands[k]) } else { Fingers::RELAXED }, dt);
        }

        let now = worn::Now {
            body: b,
            head: joint,
            eyes: self.tall.eyes,
            yaw: if self.begun { self.stand.says } else { solve::facing(head.turn) },
            elbows: [0, 1].map(|k| self.joints.at[body::arm(k) + 2]),
            shoulders: [0, 1].map(|k| self.joints.at[body::arm(k) + 1]),
            hands: wrists,
            speed: self.stand.fast(),
        };
        if self.worn.calibrating() {
            let pulled = i.hands.map(|h| h.trigger);
            if pulled.iter().all(|t| *t < 0.3) {
                self.armed = true;
            }
            if self.asked || (self.armed && pulled.iter().all(|t| *t > 0.6)) {
                self.worn.finish(&now);
            }
        }
        self.asked = false;
        self.worn.step(i.seen, &now, dt);
        let straight = self.worn.calibrating();
        let held = if straight { [Held::default(); who::N] } else { self.worn.held() };
        let by = held.map(|h| h.much > 0.0);
        let was = std::mem::replace(&mut self.by, by);
        let other = |r: usize| by[r] != was[r] || held[r].otherwise();
        let feet = [held[worn::FEET], held[worn::FEET + 1]];
        let hips = held[worn::WAIST];
        let g = self.stand.step(&stand::Known { body: b, head: joint, hands: wrists, hips: (hips.at, hips.much), feet: feet.map(|f| (f.at, f.much)), straight, dt });
        let j = &mut self.joints;
        let mut trunk = solve::Trunk {
            hips: g.hips.slerp(hips.at.turn, hips.much).normalize(),
            chest: g.chest.slerp(held[worn::CHEST].at.turn, held[worn::CHEST].much).normalize(),
            chest_held: held[worn::CHEST].much,
            hips_at: hips.at.at,
            hips_held: hips.much,
            stretch: self.how.lock == Lock::Both,
        };
        solve::trunk(b, j, joint, &trunk);
        // Feet that stand where trackers have them, farther than this avatar's legs reach: the hips give way.
        for _ in 0..2 {
            let mut pull = Vec3::ZERO;
            for (k, f) in feet.iter().enumerate().filter(|(_, f)| f.much > 0.0) {
                let l = body::leg(k);
                let to = f.at.at - (j.at[body::HIPS] + j.turn[body::HIPS] * b.off[l]);
                let over = (to.length() - 0.985 * (b.long(l + 1) + b.long(l + 2))).max(0.0);
                let pulls = to.normalize_or_zero() * over * f.much * near_ground(b, k, &f.at);
                if pulls.length_squared() > pull.length_squared() {
                    pull = pulls;
                }
            }
            if pull.length() < 0.003 * b.unit {
                break;
            }
            (trunk.hips_at, trunk.hips_held) = (j.at[body::HIPS] + pull, 1.0);
            solve::trunk(b, j, joint, &trunk);
        }
        let trunk = [worn::WAIST, worn::CHEST, worn::FEET, worn::FEET + 1];
        // (What is guessed of the one goes by what is known of the others.)
        let changed = trunk.into_iter().any(other);
        self.passing.over(b, j, (changed, by[worn::WAIST] || by[worn::CHEST]), dt);
        for k in 0..2 {
            let (at, there) = self.hands[k];
            let hangs = hangs(b, j, k);
            let end = if there >= 1.0 { at } else { hangs.toward(at, smooth(there)) };
            let seen = |r: usize| Some(held[r + k].at.at).filter(|_| by[r + k]);
            let (middle, middle_held) = self.elbows[k].over(seen(worn::ELBOWS), other(worn::ELBOWS + k), self.begun, dt);
            solve::arm_to(&self.rig, b, j, k, &Limb { end, middle, middle_held, toes: 0.0 }, &mut self.arms[k]);
            let foot = feet[k];
            let asked = if foot.much > 0.0 { (foot.at, near_ground(b, k, &foot.at)) } else { (g.ankles[k], g.heels[k]) };
            let tracked = by[worn::FEET + k];
            let (end, toes) = self.feet[k].over(asked, foot.was, (if tracked { other(worn::FEET + k) } else { changed }, tracked), dt);
            let l = body::leg(k);
            let from = j.at[body::HIPS] + j.turn[body::HIPS] * b.off[l];
            let kick = if tracked { self.feet[k].went() - (joint.at - self.head_was) } else { Vec3::ZERO };
            let free = tracked && self.feet[k].is_there() && self.passing.is_there();
            let end = Pose { at: joint.at + self.bends[k].over(from - joint.at, end.at - joint.at, (b.long(l + 1), b.long(l + 2)), free, kick, dt), ..end };
            let (middle, middle_held) = self.knees[k].over(seen(worn::KNEES), other(worn::KNEES + k), self.begun, dt);
            solve::leg_to(&self.rig, b, j, k, &Limb { end, middle, middle_held, toes });
        }
        self.head_was = joint.at;
        self.write(dt);
        self.begun = true;
        self.calibration.known = self.worn.known();
        let c = &mut self.calibration;
        (c.ended, c.finished, c.away, c.wants_steps) = (self.worn.ended, self.worn.finished, self.worn.away(), self.worn.wants_steps());
        self.worn.second(&mut self.calibration.second);
        self.worn.list(&mut self.calibration.trackers);
        for t in &mut self.calibration.trackers {
            t.part = t.role.map(|r| self.joints.at[self.body.part(r)]);
        }
    }

    fn write(&mut self, dt: f32) {
        let (b, j) = (&self.body, &self.joints);
        j.write(b, self.rig.own_scale(), self.rig.floor, solve::facing(j.turn[body::HIPS]), self.view.at, &mut self.skel);
        self.skel.update_world();
        for k in 0..2 {
            self.rig.close_hand(&mut self.skel, k, &self.fingers[k], j.turn[body::arm(k) + 3]);
        }
        let (mut face, by_itself) = self.living.step(dt);
        let told = self.told.as_ref();
        let [up, down, left, right] = self.rig.eyes_reach();
        let eyes = told.and_then(|t| t.eyes).unwrap_or([by_itself; 2]);
        let x = eyes.map(|e| e.x.clamp(-left * 0.7, right * 0.7));
        let y = ((eyes[0].y + eyes[1].y) * 0.5).clamp(-down * 0.7, up * 0.7);
        self.shaped.clear();
        self.rig.eyes_to(&mut self.skel, x, y, &mut self.shaped);
        if told.is_some_and(|t| t.lids) {
            (face.blink_l, face.blink_r) = (0.0, 0.0);
        }
        self.rig.jaw_to(&mut self.skel, told.map_or(0.0, |t| t.jaw));
        self.rig.faces.weights(&face, &mut self.shaped);
        self.shaped.extend(told.into_iter().flat_map(|t| &t.shaped));
        if !self.begun {
            self.chains.iter_mut().for_each(|c| c.reset(&self.skel));
        }
        for c in &mut self.chains {
            c.step(&mut self.skel, dt);
        }
    }

    /// These do not swing by themselves from now on, and all others do.
    pub fn hold_still(&mut self, still: &crate::swings::Still) {
        for c in &mut self.chains {
            c.hold_still(still.contains(&c.kind), &self.skel);
        }
    }

    /// The pose of this moment, its head as large as it is. Unity's space, metres.
    pub fn skeleton(&self) -> &Skeleton {
        &self.skel
    }

    /// The skin's matrices, in the order of `binds`. Without `head`, all that hangs from the head's bone is drawn to one point in it.
    pub fn palette(&self, head: bool, out: &mut Vec<Mat4>) {
        let gone = Mat4::from_cols(Vec4::ZERO, Vec4::ZERO, Vec4::ZERO, self.skel.world[self.rig.head_bone()].w_axis);
        out.clear();
        out.extend(self.binds.iter().zip(&self.on_head).map(|((b, bind), on)| if *on && !head { gone } else { self.skel.world[*b] * *bind }));
    }

    /// Between the person's eyes, where the avatar's view point is. Unity's space.
    pub fn eyes(&self) -> Vec3 {
        self.view.at
    }

    /// The face's blend shapes now (it blinks): for the mirror.
    pub fn shaped(&self) -> &[Shaped] {
        &self.shaped
    }

    /// The person's own face, to write into: it holds from the next step on; none: the avatar's by itself. Only shapes the model kept move
    /// ([`crate::face::Faces::used`]).
    pub fn face_told(&mut self) -> &mut Option<FaceTold> {
        &mut self.told
    }

    /// The hips go by a tracker now.
    pub fn tracked(&self) -> bool {
        self.by[worn::WAIST]
    }

    pub fn calibration(&self) -> &Calibration {
        &self.calibration
    }

    /// The avatar stands straight under the head until both triggers are pulled ([`Self::step`] then finishes by itself) or one of
    /// the two below is called.
    pub fn start_calibrating(&mut self) {
        self.armed = false;
        self.worn.start();
    }
    pub fn finish_calibrating(&mut self) {
        self.asked = true;
    }
    /// Back to what was there before.
    pub fn cancel_calibrating(&mut self) {
        self.worn.cancel();
    }

    /// It is put on, now or once more: of whatever was before it knows nothing.
    pub fn begin(&mut self, how: How) {
        self.skel.reset_pose();
        self.skel.update_world();
        (self.how, self.tall, self.begun, self.view) = (how, Tall::new(&how), false, Pose::HERE);
        (self.joints, self.stand, self.arms) = (Joints::default(), Stand::default(), Default::default());
        (self.passing, self.feet, self.by) = (Default::default(), Default::default(), [false; who::N]);
        (self.elbows, self.knees, self.bends) = (Default::default(), Default::default(), Default::default());
        (self.hands, self.fingers) = ([(Pose::HERE, 0.0); 2], [Fingers::RELAXED; 2]);
        (self.worn, self.armed, self.asked, self.calibration) = (Worn::default(), false, false, Calibration::default());
        (self.told, self.living) = (None, face::Living::default());
        self.shaped.clear();
    }

    /// It is put on in place of `was`: where the person's trackers sit, how tall they are and what their hands do is theirs, and goes on.
    pub fn goes_on(&mut self, was: &Self) {
        self.begin(was.how);
        (self.worn, self.tall, self.hands, self.fingers) = (was.worn.clone(), was.tall, was.hands, was.fingers);
        (self.armed, self.asked, self.calibration) = (was.armed, was.asked, was.calibration.clone());
    }

    /// The person's calibration, to be taken up again later; none while there is none.
    pub fn kept(&self) -> Option<Kept> {
        self.worn.kept()
    }
    /// Where SteamVR's standing universe is now in the space the headset itself is tracked in (none: not known), which devices the driver has lined up
    /// with the headset (a bit each), and by what it has just put those elsewhere, in the standing universe. All as SteamVR gives places.
    pub fn room(&mut self, ground: Option<Pose>, lined: u64, by: Option<Pose>) {
        self.worn.room(ground.map(Pose::flipped), lined, by.map(Pose::flipped));
    }

    /// Those of before, the likeliest first: the one that knows most of the trackers that are there is taken up as soon as one of them is, and holds
    /// until the person calibrates again, or the trackers turn out to sit elsewhere.
    pub fn recall(&mut self, kept: Vec<Kept>) {
        // So high their eyes were the last time: whoever puts the headset on sitting is as tall. (Until they stand; and where VRChat was told another
        // height since, that is theirs.)
        let told = self.how.height;
        if let Some(k) = kept.first().filter(|k| !self.tall.seen && told.is_none_or(|h| (0.95..1.08).contains(&(k.eyes / (h * EYES))))) {
            (self.tall.eyes, self.tall.seen) = (k.eyes, told.is_none());
        }
        self.worn.recall(kept);
    }

    /// What is tracked, to be shown as the person calibrates: each point, and the place on the avatar it is for.
    pub fn points(&self, out: &mut Vec<Point>) {
        out.clear();
        out.push(Point { at: self.view.at, part: None, how: Taken::Yes, head: true, outline: false });
        for (k, (hand, there)) in self.hands.iter().enumerate().filter(|(_, h)| h.0 != Pose::HERE) {
            let how = if *there >= 1.0 { Taken::Yes } else { Taken::Lost };
            out.push(Point { at: hand.at, part: Some(self.joints.at[body::arm(k) + 3]).filter(|_| *there >= 1.0), how, head: false, outline: false });
        }
        out.extend(self.calibration.trackers.iter().map(|t| {
            let how = if !t.seen { Taken::Lost } else if t.role.is_some() { Taken::Yes } else { Taken::No };
            Point { at: t.at.at, part: t.part.filter(|_| t.seen), how, head: false, outline: false }
        }));
    }

    /// The trackers alone, to be shown while the avatar is simply worn: where each is, and whether it is tracked and taken for a part.
    pub fn outlines(&self, out: &mut Vec<Point>) {
        self.points(out);
        out.drain(..out.len() - self.calibration.trackers.len());
        // (Where a lost one was last is nothing to look at all day.)
        out.retain(|p| p.how != Taken::Lost);
        out.iter_mut().for_each(|p| p.outline = true);
    }
}

/// How far the toes of a foot there stay on the ground: 1 where its ball is on it.
fn near_ground(b: &Body, k: usize, foot: &Pose) -> f32 {
    let ball = foot.at + foot.turn * Vec3::new(0.0, -b.stood(body::leg(k) + 2).y, b.ball);
    1.0 - smooth((ball.y / b.unit - 0.02) / 0.05)
}

/// Where the wrist of an arm that nothing holds is.
fn hangs(b: &Body, j: &Joints, k: usize) -> Pose {
    let (a, sg, chest) = (body::arm(k), body::side(k), j.turn[b.chest]);
    let from = j.at[b.chest] + chest * (b.off[a] + b.off[a + 1]);
    let upright = Quat::from_rotation_y(solve::facing(chest));
    let long = b.long(a + 2) + b.long(a + 3);
    Pose::new(from + upright * (Vec3::new(sg * 0.16, -0.95, 0.12) * long), upright * Quat::from_rotation_y(-sg * 0.35) * Quat::from_rotation_x(-0.2))
}
