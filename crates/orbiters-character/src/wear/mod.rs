//! The avatar worn in SteamVR, as VRChat wears it: from where the headset, the controllers and any trackers are to the pose of
//! every bone. Arithmetic only: no SteamVR, no graphics card, no clock of its own.
//!
//! What comes in is as OpenVR gives it: the STANDING space, metres, right-handed, -Z ahead. Everything that comes out
//! ([`Wearer::skeleton`], [`Wearer::palette`], [`Wearer::eyes`], [`Wearer::calibration`]) is the same space with Z turned
//! round, as Unity has it (left-handed, +Z ahead): [`Pose::flipped`] takes one to the other, either way.
use crate::physbone::PhysBoneChain;
use crate::rig::{Rig, Shaped};
use crate::skeleton::Skeleton;
use glam::{Mat4, Quat, Vec3};
use std::sync::Arc;

/// A place and a turn.
#[derive(Clone, Copy, Debug, PartialEq)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    /// Where it is on the person, its system lined up with the headset's. Unity's space.
    pub at: Pose,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Calibration {
    pub known: Known,
    /// Those that are tracked now.
    pub trackers: Vec<Tracked>,
}

/// The avatar on the person.
pub struct Wearer {
    rig: Arc<Rig>,
    skel: Skeleton,
    chains: Vec<PhysBoneChain>,
    binds: Vec<(usize, Mat4)>,
    how: How,
    head: usize,
    eyes: Vec3,
    tall: f32,
    calibration: Calibration,
    shaped: Vec<Shaped>,
}

impl Wearer {
    /// `skel` and `chains` are the [`crate::player::Player`]'s, `binds` its bones for the skin ([`crate::mesh::Model::binds`]).
    pub fn new(rig: Arc<Rig>, skel: Skeleton, chains: Vec<PhysBoneChain>, binds: Vec<(usize, Mat4)>, how: How) -> Self {
        let head = rig.head_bone();
        Self { rig, skel, chains, binds, how, head, eyes: Vec3::ZERO, tall: 0.0, calibration: Calibration::default(), shaped: vec![] }
    }

    /// Goes on to this moment. Once a frame.
    pub fn step(&mut self, i: &Input) {
        // (Stands in for the real one, which is made on its own branch: the body straight under the head, its arms as they were.)
        let _ = &self.how;
        if let Some(h) = i.seen.iter().find(|s| s.what == What::Head).and_then(|s| s.pose).map(Pose::flipped) {
            let s = &mut self.skel;
            s.reset_pose();
            s.update_world();
            let eyes = [crate::rig::Part::EyeL, crate::rig::Part::EyeR].map(|p| self.rig.part(s, p).0);
            let eyes = (eyes[0] + eyes[1]) * 0.5;
            let in_head = s.world[self.head].inverse().transform_point3(eyes);
            let turned = s.world_rot[self.head];
            if self.tall == 0.0 {
                self.tall = (h.at.y / eyes.y).clamp(0.3, 3.0);
            }
            let ahead = h.turn * Vec3::Z;
            let body = Quat::from_rotation_y(ahead.x.atan2(ahead.z));
            let roots: Vec<usize> = (0..s.len()).filter(|b| s.parent(*b).is_none()).collect();
            for b in &roots {
                (s.local_pos[*b], s.local_rot[*b], s.local_scale[*b]) = (body * (s.local_pos[*b] * self.tall), body * s.local_rot[*b], s.local_scale[*b] * self.tall);
            }
            s.update_world();
            s.set_world_rot(self.head, h.turn * turned);
            s.update_world();
            let off = h.at - s.world[self.head].transform_point3(in_head);
            roots.iter().for_each(|b| s.local_pos[*b] += off);
            s.update_world();
            self.eyes = h.at;
        }
        for c in &mut self.chains {
            c.step(&mut self.skel, i.dt);
        }
    }

    /// The pose of this moment, its head as large as it is. Unity's space, metres.
    pub fn skeleton(&self) -> &Skeleton {
        &self.skel
    }

    /// The skin's matrices, in the order of `binds`. Without `head`, all that hangs from the head's bone is drawn to one point in it.
    pub fn palette(&self, head: bool, out: &mut Vec<Mat4>) {
        let gone = Mat4::from_cols(glam::Vec4::ZERO, glam::Vec4::ZERO, glam::Vec4::ZERO, self.skel.world[self.head].w_axis);
        out.clear();
        out.extend(self.binds.iter().map(|(b, bind)| if head || !self.skel.under(*b, self.head) { self.skel.world[*b] * *bind } else { gone }));
    }

    /// Between the person's eyes, where the avatar's view point is. Unity's space.
    pub fn eyes(&self) -> Vec3 {
        self.eyes
    }

    /// The face's blend shapes now (it blinks): for the mirror.
    pub fn shaped(&self) -> &[Shaped] {
        &self.shaped
    }

    pub fn calibration(&self) -> &Calibration {
        &self.calibration
    }

    /// The avatar stands straight under the head until both triggers are pulled ([`Self::step`] then finishes by itself) or one of
    /// the two below is called.
    pub fn start_calibrating(&mut self) {}
    pub fn finish_calibrating(&mut self) {}
    /// Back to what was there before.
    pub fn cancel_calibrating(&mut self) {}
}
