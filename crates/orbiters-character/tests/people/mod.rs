//! Made-up people in the room: somebody of any height who moves by [`Rig`]'s own poses (not by what is tested), with a headset,
//! controllers and trackers on them, as SteamVR would report those.
#![allow(dead_code)]
use orbiters_character::ctx::Ctx;
use orbiters_character::frame::{Frame, Root};
use orbiters_character::glam::{Mat4, Quat, Vec3};
use orbiters_character::format::Character;
use orbiters_character::made_up::{Build, character};
use orbiters_character::pose::{Arm, j};
use orbiters_character::rig::{Part, Rig};
use orbiters_character::skeleton::Skeleton;
use orbiters_character::wear::{HandInput, How, Input, Known, Pose, Role, Seen, Wearer, What};
use std::sync::Arc;

/// Eyes of someone this tall, as the made-up avatar's view point sees them.
pub const EYES: f32 = 0.936;

/// A tracker on somebody.
#[derive(Clone, Copy, Debug)]
pub struct Worn {
    pub id: u32,
    /// Its own whatever number it has: the first it had.
    pub key: u32,
    pub on: Role,
    /// On the bone, metres and turned any way.
    pub mount: Pose,
    pub system: u64,
    /// Where its system has its zero, in the headset's: (turn about the vertical, shift).
    pub space: (f32, Vec3),
    pub said: Option<Role>,
    pub lost: bool,
}

pub struct Person {
    pub rig: Arc<Rig>,
    pub ctx: Ctx,
    pub skel: Skeleton,
    pub size: f32,
    pub worn: Vec<Worn>,
    pub hands: [HandInput; 2],
    pub hands_lost: [bool; 2],
    /// The controllers in the hands: how they sit there.
    pub grips: [Pose; 2],
    noise: u32,
}

fn bone_of(r: Role) -> &'static str {
    match r {
        Role::Waist => "Hips",
        Role::Chest => "Chest",
        Role::FootL => "Left ankle",
        Role::FootR => "Right ankle",
        Role::KneeL => "Left leg",
        Role::KneeR => "Right leg",
        Role::ElbowL => "Left arm",
        Role::ElbowR => "Right arm",
        Role::Other => "Hips",
    }
}
/// Where people strap one on, from the bone's place, in the body's own axes when it stands neutral, for somebody of 1.7 m.
fn strapped(r: Role) -> Vec3 {
    match r {
        Role::Waist => Vec3::new(0.02, 0.02, 0.12),
        Role::Chest => Vec3::new(0.0, 0.12, 0.13),
        Role::FootL | Role::FootR => Vec3::new(0.0, 0.0, 0.07),
        Role::KneeL | Role::KneeR => Vec3::new(0.0, -0.36, 0.08),
        Role::ElbowL => Vec3::new(-0.05, -0.20, 0.0),
        Role::ElbowR => Vec3::new(0.05, -0.20, 0.0),
        Role::Other => Vec3::new(0.0, 0.0, 0.3),
    }
}

impl Person {
    pub fn new(build: Build, height: f32) -> Self {
        let c = character(build);
        let (rig, skel) = Rig::new(&c).unwrap();
        let rig = Arc::new(rig);
        let ctx = Ctx::new(rig.clone(), Arc::new(skel.clone()));
        // As tall as asked by the eyes: the made-up one has its view point there.
        let size = height * EYES / (c.view_position.y);
        let hands = [HandInput { thumb_touched: true, trigger_touched: true, grip: 0.4, ..HandInput::default() }; 2];
        Self { rig, ctx, skel, size, worn: vec![], hands, hands_lost: [false; 2], grips: [Pose::HERE; 2], noise: 7 }
    }

    pub fn frame(&self) -> Frame {
        Frame::new(&self.ctx)
    }

    /// Takes this pose, in the room.
    pub fn pose(&mut self, f: &Frame) {
        self.rig.apply(&mut self.skel, f);
        self.skel.local_scale[0] *= self.size;
        self.skel.local_pos[0] *= self.size;
        self.skel.update_world();
    }

    pub fn part(&self, p: Part) -> (Vec3, Quat) {
        self.rig.part(&self.skel, p)
    }
    pub fn bone(&self, name: &str) -> Vec3 {
        self.skel.world_pos(self.skel.find(name).unwrap())
    }
    pub fn eyes(&self) -> Vec3 {
        let (l, r) = (self.skel.find("Eye_L").unwrap(), self.skel.find("Eye_R").unwrap());
        (self.skel.world_pos(l) + self.skel.world_pos(r)) * 0.5 + self.part(Part::Head).1 * Vec3::Z * self.view_ahead()
    }
    fn view_ahead(&self) -> f32 {
        0.14 * 0.135 * self.rig.unit * self.size
    }

    pub fn wear(&mut self, id: u32, on: Role, turned: Quat, system: u64, space: (f32, Vec3)) {
        let k = self.rig.unit * self.size / 0.94;
        self.worn.push(Worn { id, key: id, on, mount: Pose::new(strapped(on) * k, turned), system, space, said: None, lost: false });
    }

    fn jitter(&mut self) -> Vec3 {
        let mut one = || {
            self.noise = self.noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.noise >> 16) as f32 / 65536.0 - 0.5
        };
        Vec3::new(one(), one(), one())
    }

    /// Where a tracker really is, in the headset's space (Unity's axes).
    pub fn tracker(&self, w: &Worn) -> Pose {
        let bone = self.skel.find(bone_of(w.on)).unwrap();
        let part = match w.on {
            Role::Waist | Role::Other => Part::Hips,
            Role::Chest => Part::UpperChest,
            Role::FootL => Part::FootL,
            Role::FootR => Part::FootR,
            Role::KneeL => Part::ThighL,
            Role::KneeR => Part::ThighR,
            Role::ElbowL => Part::UpperArmL,
            Role::ElbowR => Part::UpperArmR,
        };
        Pose::new(self.skel.world_pos(bone), self.part(part).1).of(w.mount)
    }

    /// What SteamVR sees of it now.
    pub fn seen(&mut self) -> Vec<Seen> {
        let mut out = vec![];
        let head = Pose::new(self.eyes(), self.part(Part::Head).1);
        out.push(Seen { id: 0, key: 0, what: What::Head, system: 1, pose: Some(head.flipped()), said: None });
        for (k, (name, part)) in [("Left wrist", Part::HandL), ("Right wrist", Part::HandR)].into_iter().enumerate() {
            let wrist = Pose::new(self.bone(name), self.part(part).1);
            let pose = (!self.hands_lost[k]).then(|| controller(k, wrist, &self.hands[k]).flipped());
            out.push(Seen { id: 1 + k as u32, key: 0, what: if k == 0 { What::HandL } else { What::HandR }, system: 1, pose, said: None });
        }
        for i in 0..self.worn.len() {
            let w = self.worn[i];
            let real = self.tracker(&w);
            // Half a millimetre of noise, as trackers have.
            let at = Pose::new(real.at + self.jitter() * 0.001, real.turn);
            let space = Pose::new(w.space.1, Quat::from_rotation_y(w.space.0));
            let told = space.inverse().of(at);
            out.push(Seen { id: w.id, key: 0x5e41 + u64::from(w.key), what: What::Tracker, system: w.system, pose: (!w.lost).then(|| told.flipped()), said: w.said });
        }
        out
    }

    pub fn wearer(&self, build: Build, how: How) -> Wearer {
        wearer(build, how)
    }

    pub fn step(&mut self, w: &mut Wearer, f: &Frame, dt: f32) {
        self.pose(f);
        let seen = self.seen();
        w.step(&Input { seen: &seen, hands: self.hands, dt });
    }
}

pub fn wearer(build: Build, how: How) -> Wearer {
    wearer_of(&character(build), how)
}
pub fn wearer_of(c: &Character, how: How) -> Wearer {
    let (rig, skel) = Rig::new(c).unwrap();
    let model = orbiters_character::mesh::Model::new(c, &skel, &rig.faces, rig.floor).unwrap();
    Wearer::new(Arc::new(rig), skel, vec![], model.binds, how)
}

/// Somebody of 1.75 m in this pose for a few seconds and the avatar on them: by head and hands alone, or with trackers on waist and feet of which
/// the waist's is `off` by so much since they calibrated.
pub fn worn_in(avatar: &Character, off: Option<Vec3>, pose: fn(&Person, f32) -> Frame) -> (Person, Wearer) {
    let mut p = Person::new(Build::HUMAN, 1.75);
    if off.is_some() {
        for (k, on) in [Role::Waist, Role::FootL, Role::FootR].into_iter().enumerate() {
            p.wear(10 + k as u32, on, Quat::from_rotation_y(0.7 + k as f32), 2, (0.0, Vec3::ZERO));
        }
    }
    let mut w = wearer_of(avatar, How { height: Some(1.75), ..How::default() });
    let mut step = |p: &mut Person, w: &mut Wearer, f: &Frame| {
        p.pose(f);
        let seen = p.seen();
        w.room(Some(Pose::HERE), 0b111 << 10, None);
        w.step(&Input { seen: &seen, hands: p.hands, dt: 1.0 / 72.0 });
    };
    let stand = poses()[0].1;
    for i in 0..160 {
        if off.is_some() && i == 60 {
            w.start_calibrating();
        }
        if off.is_some() && i == 100 {
            w.finish_calibrating();
        }
        let f = stand(&p, 0.0);
        step(&mut p, &mut w, &f);
    }
    if let Some(off) = off {
        assert_eq!(w.calibration().known, Known::Done);
        p.worn[0].mount.at += off;
    }
    for i in 0..420 {
        let k = (i as f32 / 90.0).min(1.0);
        let f = pose(&p, k * k * (3.0 - 2.0 * k));
        step(&mut p, &mut w, &f);
    }
    (p, w)
}

/// The controller whose hand is there: SteamVR's own hand on it, the other way round.
fn controller(k: usize, wrist: Pose, _h: &HandInput) -> Pose {
    let (p, q) = (Vec3::new(0.034_038, 0.036_503, 0.164_722), Quat::from_xyzw(-0.078_608, 0.920_279, -0.379_296, -0.055_147));
    let on = if k == 1 { Pose::new(p, q) } else { Pose::new(Vec3::new(-p.x, p.y, p.z), Quat::from_xyzw(q.x, -q.y, -q.z, q.w)) };
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let bone = Pose::new(wrist.at, wrist.turn * Quat::from_xyzw(0.0, half, half, 0.0).inverse());
    bone.of(Pose::new(on.at, on.turn.normalize()).flipped().inverse())
}

fn arm(fwd: f32, side: f32, twist: f32, elbow: f32, forearm: f32) -> Arm {
    Arm { fwd, side, twist, elbow, forearm, ..Arm::default() }
}

/// The made-up avatars, and those of the files `CHARACTERS` names.
pub fn bodies() -> Vec<(String, Character)> {
    let made_up = [("human", Build::HUMAN), ("small", Build::SMALL), ("paws", Build::DIGITIGRADE)].map(|(n, b)| (n.to_string(), character(b)));
    let files = std::env::var("CHARACTERS").unwrap_or_default();
    let files = files.split(';').filter(|f| !f.is_empty()).filter_map(|f| {
        let name = std::path::Path::new(f).file_stem()?.to_string_lossy().into_owned();
        Some((name, Character::read(&std::fs::read(f).ok()?[..]).map_err(|e| println!("{f}: {e}")).ok()?))
    });
    made_up.into_iter().chain(files).collect()
}

/// Down to something that lies on the ground, knees a little bent.
pub fn reaches_down(p: &Person, k: f32) -> Frame {
    let mut f = p.frame();
    f.pose = orbiters_character::anim::stand::relaxed().torso(j(48.0 * k, 0.0, 0.0)).gaze(j(6.0 * k, 0.0, 0.0));
    f.pose.pelvis.pitch = 52.0 * k;
    f.pose.hips = Vec3::new(0.0, -0.20, -0.30) * k;
    let a = arm(95.0, 4.0, 0.0, 8.0, 0.0);
    (f.pose.arm_l, f.pose.arm_r) = (f.pose.arm_l.mix(a, k), f.pose.arm_r.mix(a, k));
    f
}

/// Somebody's poses by name, each from the standing one (`k` 0) to all of it (1).
pub fn poses() -> Vec<(&'static str, fn(&Person, f32) -> Frame)> {
    vec![
        ("stand", |p, _| {
            let mut f = p.frame();
            f.pose = orbiters_character::anim::stand::relaxed();
            f
        }),
        ("ready", |p, k| {
            let mut f = p.frame();
            f.pose = orbiters_character::anim::stand::relaxed();
            let a = arm(18.0, 8.0, 14.0, 88.0, 30.0);
            f.pose.arm_l = f.pose.arm_l.mix(a, k);
            f.pose.arm_r = f.pose.arm_r.mix(a, k);
            f
        }),
        ("crouch", |p, k| {
            let mut f = p.frame();
            f.pose = orbiters_character::anim::stand::relaxed().torso(j(24.0 * k, 0.0, 0.0)).gaze(j(-22.0 * k, 0.0, 0.0));
            f.pose.hips = Vec3::new(0.0, -0.45, -0.20) * k;
            f.pose.pelvis.pitch = 14.0 * k;
            let a = arm(45.0, 12.0, 10.0, 70.0, 20.0);
            (f.pose.arm_l, f.pose.arm_r) = (f.pose.arm_l.mix(a, k), f.pose.arm_r.mix(a, k));
            f
        }),
        ("lean", |p, k| {
            let mut f = p.frame();
            f.pose = orbiters_character::anim::stand::relaxed().torso(j(34.0 * k, 0.0, 0.0)).gaze(j(-10.0 * k, 0.0, 0.0));
            f.pose.pelvis.pitch = 34.0 * k;
            f.pose.hips = Vec3::new(0.0, -0.03, -0.17) * k;
            let a = arm(75.0, 5.0, 0.0, 15.0, 0.0);
            (f.pose.arm_l, f.pose.arm_r) = (f.pose.arm_l.mix(a, k), f.pose.arm_r.mix(a, k));
            f
        }),
        ("reach up", |p, k| {
            let mut f = p.frame();
            f.pose = orbiters_character::anim::stand::relaxed().torso(j(-4.0 * k, 0.0, 6.0 * k)).gaze(j(-22.0 * k, 0.0, 0.0));
            f.pose.arm_l = f.pose.arm_l.mix(arm(155.0, 20.0, 0.0, 22.0, 0.0), k);
            f.pose.arm_r = f.pose.arm_r.mix(arm(120.0, 45.0, 0.0, 60.0, 0.0), k);
            f
        }),
        ("reach across", |p, k| {
            let mut f = p.frame();
            f.pose = orbiters_character::anim::stand::relaxed().torso(j(3.0 * k, -24.0 * k, 0.0)).gaze(j(6.0 * k, -14.0 * k, 0.0));
            f.pose.arm_r = f.pose.arm_r.mix(arm(80.0, -38.0, 10.0, 28.0, 20.0), k);
            f
        }),
        ("turned", |p, k| {
            let mut f = p.frame();
            f.root = Root::at(Vec3::ZERO, 130.0 * k);
            f.feet = p.ctx.stand(&f.root);
            f.pose = orbiters_character::anim::stand::relaxed();
            f
        }),
        ("look aside", |p, k| {
            let mut f = p.frame();
            f.pose = orbiters_character::anim::stand::relaxed().gaze(j(0.0, 58.0 * k, 0.0));
            f
        }),
        ("look down", |p, k| {
            let mut f = p.frame();
            f.pose = orbiters_character::anim::stand::relaxed().gaze(j(58.0 * k, 0.0, 0.0)).torso(j(8.0 * k, 0.0, 0.0));
            f
        }),
        ("sit on the floor", |p, k| {
            let mut f = p.frame();
            f.pose = orbiters_character::anim::stand::relaxed().torso(j(12.0 * k, 0.0, 0.0)).gaze(j(-6.0 * k, 0.0, 0.0));
            f.pose.hips = Vec3::new(0.0, -0.84, -0.35) * k;
            f.pose.pelvis.pitch = -14.0 * k;
            for (i, foot) in f.feet.iter_mut().enumerate() {
                let sg = if i == 0 { -1.0 } else { 1.0 };
                foot.pos += Vec3::new(sg * 0.05, 0.0, 0.18) * k;
                foot.roll = -20.0 * k;
            }
            let a = arm(35.0, 10.0, 5.0, 45.0, 10.0);
            (f.pose.arm_l, f.pose.arm_r) = (f.pose.arm_l.mix(a, k), f.pose.arm_r.mix(a, k));
            f
        }),
        ("a leg raised", |p, k| {
            let mut f = p.frame();
            f.pose = orbiters_character::anim::stand::relaxed().torso(j(0.0, 0.0, 3.0 * k));
            f.pose.hips.x = -0.09 * k;
            f.feet[1].hold = 1.0 - k;
            f.pose.leg_r.fwd = 80.0;
            f.pose.leg_r.knee = 75.0;
            let a = arm(10.0, 40.0, 0.0, 30.0, 0.0);
            (f.pose.arm_l, f.pose.arm_r) = (f.pose.arm_l.mix(a, k), f.pose.arm_r.mix(a, k));
            f
        }),
        ("sit on a chair", |p, k| {
            let mut f = p.frame();
            f.pose = orbiters_character::anim::stand::relaxed().torso(j(4.0 * k, 0.0, 0.0));
            f.pose.hips = Vec3::new(0.0, -0.44, -0.30) * k;
            f.pose.pelvis.pitch = -4.0 * k;
            for foot in &mut f.feet {
                foot.pos += Vec3::new(0.0, 0.0, 0.16) * k;
            }
            let a = arm(30.0, 8.0, 0.0, 60.0, 30.0);
            (f.pose.arm_l, f.pose.arm_r) = (f.pose.arm_l.mix(a, k), f.pose.arm_r.mix(a, k));
            f
        }),
        ("hands to the head", |p, k| {
            let mut f = p.frame();
            f.pose = orbiters_character::anim::stand::relaxed();
            let a = arm(70.0, 60.0, 0.0, 128.0, 0.0);
            (f.pose.arm_l, f.pose.arm_r) = (f.pose.arm_l.mix(a, k), f.pose.arm_r.mix(a, k));
            f
        }),
        ("a hand behind the back", |p, k| {
            let mut f = p.frame();
            f.pose = orbiters_character::anim::stand::relaxed();
            f.pose.arm_l = f.pose.arm_l.mix(arm(-38.0, 12.0, -50.0, 75.0, 0.0), k);
            f.pose.arm_r = f.pose.arm_r.mix(arm(60.0, -20.0, 40.0, 110.0, 30.0), k);
            f
        }),
        ("arms out", |p, k| {
            let mut f = p.frame();
            f.pose = orbiters_character::anim::stand::relaxed();
            let a = arm(0.0, 90.0, 0.0, 3.0, 60.0);
            (f.pose.arm_l, f.pose.arm_r) = (f.pose.arm_l.mix(a, k), f.pose.arm_r.mix(a, k));
            f
        }),
    ]
}

/// The skeleton as large as its avatar was made, its hips over the middle: how the stage draws one.
pub fn on_stage(s: &Skeleton, hips: usize, size: f32) -> Skeleton {
    let mut s = s.clone();
    let at = s.world_pos(hips);
    let m = Mat4::from_scale(Vec3::splat(1.0 / size)) * Mat4::from_translation(-Vec3::new(at.x, 0.0, at.z));
    let root = s.local_pos[0];
    s.local_pos[0] = m.transform_point3(root);
    s.local_scale[0] /= size;
    s.update_world();
    s
}
