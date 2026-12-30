//! Where the trackers are on the person: exactly where SteamVR has them once anybody has lined their system up with the headset's, and on the body by
//! common sense until then, whatever SteamVR's roles say, and however the play space goes under them.
mod people;
use orbiters_character::frame::{Frame, Root};
use orbiters_character::glam::{Quat, Vec3};
use orbiters_character::made_up::Build;
use orbiters_character::rig::Part;
use orbiters_character::wear::{How, Input, Kept, Known, Pose, Role, Seen, Wearer, What};
use people::*;
use std::f32::consts::{PI, TAU};

const DT: f32 = 1.0 / 72.0;
const TALL: f32 = 1.75;
/// The first headset session of 2026-12-29: which tracker is worn where, and what SteamVR's settings had of each. All of another day.
const STALE: [(Role, Option<Role>); 3] = [(Role::Waist, None), (Role::FootL, Some(Role::FootR)), (Role::FootR, Some(Role::Waist))];

struct Scene {
    p: Person,
    w: Wearer,
    t: f32,
    /// The standing universe in the space the headset is tracked in, Unity's axes.
    ground: Pose,
    lined: bool,
    /// One that lies in the room.
    lies: Option<(u32, u64, Vec3)>,
    /// How the driver puts the trackers (over where their system has them), and by what that has just changed.
    put: Pose,
    by: Option<Pose>,
}

fn how() -> How {
    How { height: Some(TALL), ..How::default() }
}

fn scene(worn: &[(Role, Option<Role>)], space: (f32, Vec3)) -> Scene {
    let mut p = Person::new(Build::HUMAN, TALL);
    for (k, (on, said)) in worn.iter().enumerate() {
        let turned = Quat::from_rotation_y(0.7 + k as f32) * Quat::from_rotation_x(1.1 * k as f32);
        p.wear(10 + k as u32, *on, turned, 2, space);
        p.worn[k].said = *said;
    }
    Scene { p, w: wearer(Build::HUMAN, how()), t: 0.0, ground: Pose::HERE, lined: false, lies: None, put: Pose::HERE, by: None }
}

impl Scene {
    fn seen(&mut self) -> Vec<Seen> {
        let mut seen = self.p.seen();
        if let Some((id, key, at)) = self.lies {
            let pose = Some(Pose::new(at, Quat::from_rotation_x(0.4)));
            seen.push(Seen { id, key, what: What::Tracker, system: 2, pose: pose.map(Pose::flipped), said: None });
        }
        let back = self.ground.inverse();
        for s in &mut seen {
            let put = if s.what == What::Tracker { self.put } else { Pose::HERE };
            s.pose = s.pose.map(|q| back.of(put.of(q.flipped())).flipped());
        }
        seen
    }

    fn step(&mut self, f: &Frame) {
        self.p.pose(f);
        let seen = self.seen();
        self.w.room(Some(self.ground.flipped()), if self.lined { 0b111 << 10 } else { 0 }, self.by.take().map(Pose::flipped));
        self.w.step(&Input { seen: &seen, hands: self.p.hands, dt: DT });
        self.t += DT;
    }

    fn stands(&self) -> Frame {
        let mut f = self.p.frame();
        f.pose = orbiters_character::anim::stand::relaxed();
        f.pose.hips += Vec3::new(0.010 * (1.7 * self.t).sin(), 0.0, 0.010 * (1.1 * self.t).cos());
        f
    }

    fn stand(&mut self, seconds: f32) {
        for _ in 0..(seconds / DT) as usize {
            let f = self.stands();
            self.step(&f);
        }
    }

    fn calibrate(&mut self) {
        self.w.start_calibrating();
        self.stand(0.5);
        self.w.finish_calibrating();
        self.stand(1.5);
    }

    /// Two circles and a bit, ending where they began.
    fn walk(&mut self, seconds: f32, mut each: impl FnMut(&mut Self)) {
        let n = (seconds / DT) as usize;
        for i in 0..n {
            let far = i as f32 / n as f32;
            let way = TAU * 2.0 * far;
            let ahead = 90.0 * (far * 12.0).min((1.0 - far) * 12.0).min(1.0);
            let mut f = self.stands();
            f.root = Root::at(Vec3::new(way.sin(), 0.0, way.cos() - 1.0) * 0.8 / (self.p.rig.unit * self.p.size), way.to_degrees() + ahead);
            f.feet = self.p.ctx.stand(&f.root);
            self.step(&f);
            each(self);
        }
    }

    /// Where a tracker really is, in the standing universe there is now.
    fn real(&self, id: u32) -> Vec3 {
        let w = self.p.worn.iter().find(|w| w.id == id).unwrap();
        self.ground.inverse().of(self.p.tracker(w)).at
    }
    fn dot(&self, id: u32) -> Vec3 {
        self.w.calibration().trackers.iter().find(|t| t.id == id).unwrap().at.at
    }
    /// The farthest a tracker is drawn from where it is.
    fn dots_off(&self) -> f32 {
        self.p.worn.iter().map(|w| self.dot(w.id).distance(self.real(w.id))).fold(0.0, f32::max)
    }
    fn feet_off(&self) -> f32 {
        let real = |q| self.ground.inverse().of(Pose::new(self.p.part(q).0, Quat::IDENTITY)).at;
        [Part::FootL, Part::FootR].map(|q| real(q).distance(self.p.rig.part(self.w.skeleton(), q).0)).into_iter().fold(0.0, f32::max)
    }
    fn roles(&self) -> Vec<Option<Role>> {
        self.p.worn.iter().map(|w| self.w.calibration().trackers.iter().find(|t| t.id == w.id).unwrap().role).collect()
    }
    /// The farthest a tracker is drawn from the person: over the ground from under their head.
    fn away(&self) -> f32 {
        let head = self.ground.inverse().of(Pose::new(self.p.eyes(), Quat::IDENTITY)).at;
        self.p.worn.iter().map(|w| (self.dot(w.id) - head).with_y(0.0).length()).fold(0.0, f32::max)
    }
}

/// The session of 2026-12-29 as it was: the driver has the trackers right, SteamVR's roles are wrong for all three. The dots are where SteamVR has
/// the trackers, and the feet are under the person: 35 cm to their right that evening.
#[test]
fn lined_up_by_the_driver_and_every_role_of_another_day() {
    // (Told so by the driver; and by another calibrator, of which nobody tells.)
    for lined in [true, false] {
        let mut s = scene(&STALE, (0.0, Vec3::ZERO));
        s.lined = lined;
        s.stand(1.0);
        s.calibrate();
        println!("told {lined}: dots off by {:.4} m, feet by {:.3}", s.dots_off(), s.feet_off());
        // (Half a millimetre of noise is in what SteamVR says.)
        assert!(s.dots_off() < 0.002, "told {lined}: {}", s.dots_off());
        assert_eq!(s.roles(), STALE.map(|r| Some(r.0)));
        assert!(s.feet_off() < 0.03, "told {lined}: {}", s.feet_off());
        s.walk(12.0, |s| assert!(s.dots_off() < 0.002, "told {lined}, walking: {}", s.dots_off()));
        s.stand(1.0);
        assert!(s.feet_off() < 0.03 && !s.w.calibration().wants_steps, "told {lined}, having walked: {}", s.feet_off());
    }
}

/// The driver's line-up was off, the person calibrated their avatar with it, and then a tracker is shaken: it is right from there on, without another
/// calibration.
#[test]
fn a_new_line_up_takes_the_calibration_along() {
    let mut s = scene(&STALE, (0.0, Vec3::ZERO));
    s.lined = true;
    s.put = Pose::new(Vec3::new(0.22, 0.10, -0.30), Quat::from_rotation_y(-0.114));
    s.stand(1.0);
    s.calibrate();
    s.walk(8.0, |_| {});
    s.stand(0.5);
    s.by = Some(s.put.inverse());
    s.put = Pose::HERE;
    s.stand(1.5);
    println!("lined up anew: dots off by {:.4} m, feet by {:.3}", s.dots_off(), s.feet_off());
    assert!(s.dots_off() < 0.002 && s.feet_off() < 0.03, "{} {}", s.dots_off(), s.feet_off());
    assert_eq!((s.w.calibration().known, s.w.calibration().ended), (Known::Done, 0));
    // Calibrated before there was any line-up at all.
    let mut s = scene(&STALE, (0.0, Vec3::ZERO));
    s.put = Pose::new(Vec3::new(2.5, 0.4, -3.0), Quat::from_rotation_y(2.2));
    s.stand(1.0);
    s.calibrate();
    (s.by, s.lined) = (Some(s.put.inverse()), true);
    s.put = Pose::HERE;
    s.stand(1.5);
    assert!(s.dots_off() < 0.002, "{}", s.dots_off());
    assert_eq!(s.w.calibration().known, Known::Done);
}

/// The driver keeps the trackers lined up by steps nobody sees, one with nearly every picture: what their person's walking has told of how the waist's
/// tracker sits is not forgotten with each of them.
#[test]
fn followed_by_small_steps_it_is_as_if_nothing_had_moved() {
    let mut still = scene(&STALE, (0.0, Vec3::ZERO));
    let mut followed = scene(&STALE, (0.0, Vec3::ZERO));
    for s in [&mut still, &mut followed] {
        s.lined = true;
        s.stand(1.0);
        s.calibrate();
    }
    let hips = |s: &Scene| s.p.rig.part(s.w.skeleton(), Part::Hips).0;
    let follow = |s: &mut Scene| {
        let to = Pose::new(Vec3::new((0.9 * s.t).sin(), 0.0, (0.7 * s.t).cos() - 1.0) * 0.002, Quat::from_rotation_y(0.001 * s.t.sin()));
        s.by = Some(to.of(s.put.inverse()));
        s.put = to;
    };
    let mut at = vec![];
    still.walk(12.0, |s| at.push(hips(s)));
    let mut at = at.into_iter();
    let mut off = 0.0_f32;
    followed.walk(12.0, |s| {
        off = off.max(at.next().unwrap().distance(hips(s)));
        follow(s);
    });
    println!("followed, the hips are {:.1} mm from where they are otherwise", off * 1e3);
    assert!(off < 0.008, "{off}");
}

/// The driver's line-up is kept from another day, and the headset's own play space was set up anew since: it is metres off. The person comes first.
#[test]
fn a_line_up_of_a_play_space_that_is_gone_is_not_believed() {
    let mut s = scene(&STALE, (1.9, Vec3::new(2.4, 0.2, -1.8)));
    s.lined = true;
    s.stand(1.2);
    assert!(s.away() < 0.7, "{}", s.away());
    s.walk(12.0, |s| assert!(s.away() < 1.1, "walking: {}", s.away()));
    s.stand(1.0);
    println!("having walked: dots off by {:.3} m", s.dots_off());
    assert!(s.dots_off() < 0.15, "having walked: {}", s.dots_off());
    // Shaken: there.
    s.by = Some(Pose::new(s.p.worn[0].space.1, Quat::from_rotation_y(s.p.worn[0].space.0)));
    s.put = s.by.unwrap();
    s.stand(0.5);
    assert!(s.dots_off() < 0.002, "{}", s.dots_off());
}

/// A calibration written down while the avatar had the trackers beside where they were is put right as it is read.
#[test]
fn a_calibration_kept_with_the_mistake_in_it_is_put_right() {
    let mut s = scene(&STALE, (0.0, Vec3::ZERO));
    s.lined = true;
    s.stand(1.0);
    s.calibrate();
    let right = s.w.kept().unwrap();
    let mut file = serde_json::to_value(&right).unwrap();
    let (yaw, shift) = (-0.114f32, Vec3::new(-0.35, 0.134, 0.2));
    let turn = Quat::from_rotation_y(yaw);
    for t in file["trackers"].as_array_mut().unwrap() {
        let (at, q): (Vec3, Quat) = serde_json::from_value(t["at"].clone()).unwrap();
        t["at"] = serde_json::to_value((turn * at + shift, (turn * q).normalize())).unwrap();
    }
    file["spaces"] = serde_json::to_value([(2u64, yaw, shift)]).unwrap();
    let wrong: Kept = serde_json::from_value(file).unwrap();
    assert!(wrong.sound());
    for kept in [wrong, right] {
        s.w = wearer(Build::HUMAN, how());
        s.w.recall(vec![kept]);
        s.stand(1.5);
        assert_eq!(s.w.calibration().known, Known::Done);
        assert!(s.feet_off() < 0.03, "{}", s.feet_off());
    }
}

/// They walk by the stick, and turn by it: the ground goes under them, and a system that only the avatar has lined up stays on them.
#[test]
fn the_play_space_goes_under_a_second_system() {
    for turned in [0.0873, -1.3, PI] {
        let mut s = scene(&STALE, (turned, Vec3::new(1.2, 0.1, -0.7)));
        s.stand(1.0);
        s.calibrate();
        s.walk(14.0, |_| {});
        s.stand(1.0);
        let was = (s.dots_off(), s.feet_off());
        // 4 m ahead at a walk, a quarter turn about themselves, 4 m again.
        let mut most: f32 = 0.0;
        for part in 0..3 {
            for _ in 0..216 {
                let go = if part == 1 {
                    let head = s.ground.inverse().of(Pose::new(s.p.eyes(), Quat::IDENTITY)).at.with_y(0.0);
                    let q = Quat::from_rotation_y(0.5 * PI / 216.0);
                    Pose::new(head - q * head, q)
                } else {
                    Pose::new(Vec3::new(0.0, 0.0, 4.0 / 216.0), Quat::IDENTITY)
                };
                s.ground = s.ground.of(go);
                let f = s.stands();
                s.step(&f);
                most = most.max(s.dots_off());
            }
        }
        println!("turned {turned}: dots off by {:.3} m before and {most:.3} at most on the way, feet by {:.3} and {:.3}", was.0, was.1, s.feet_off());
        assert!(was.0 < 0.03 && most < was.0 + 0.01, "turned {turned}: {} then {most}", was.0);
        assert!(s.feet_off() < was.1 + 0.01, "turned {turned}: {}", s.feet_off());
        assert_eq!(s.w.calibration().ended, 0);
    }
}

/// Nobody has lined anything up, and no role is right. Within a second they lie on the person, never metres away from then on, however the person
/// stands, sits or walks in, with whatever they wear.
#[test]
fn on_the_body_by_common_sense_within_a_second() {
    let pose = |name: &str| poses().into_iter().find(|p| p.0 == name).unwrap().1;
    let feet = [(Role::FootL, Some(Role::Waist)), (Role::FootR, None)];
    let waist = [(Role::Waist, Some(Role::FootL))];
    let six = [(Role::Waist, None), (Role::FootL, Some(Role::FootR)), (Role::FootR, Some(Role::Waist)), (Role::Chest, Some(Role::KneeL)), (Role::KneeL, None), (Role::KneeR, None)];
    let far = [(0.0, Vec3::new(3.0, 0.3, -2.0)), (1.2, Vec3::new(-4.0, -0.8, 1.0)), (2.4, Vec3::new(0.5, 1.4, 5.0)), (PI, Vec3::new(2.0, 0.0, 2.0)), (-0.9, Vec3::new(-2.0, 2.4, -5.2))];
    for (name, worn, lies, how) in [
        ("this session", &STALE[..], None, "stand"),
        ("one lies on a table", &STALE[..], Some(Vec3::new(1.1, 0.75, 1.3)), "stand"),
        ("one lies across the room", &STALE[..], Some(Vec3::new(-2.6, 0.02, 0.4)), "stand"),
        ("sitting on a chair", &STALE[..], None, "sit on a chair"),
        ("two feet only", &feet[..], None, "stand"),
        ("the waist only", &waist[..], None, "stand"),
        ("six", &six[..], None, "stand"),
        ("walking in", &STALE[..], None, "walk"),
    ] {
        let (mut worst, mut later) = (0.0f32, 0.0f32);
        for space in far {
            let mut s = scene(worn, space);
            s.lies = lies.map(|at| (40, 99, at));
            let check = |s: &Scene, worst: &mut f32| {
                *worst = worst.max(s.away());
                // And as high above the ground as it is.
                for w in &s.p.worn {
                    let (dot, real) = (s.dot(w.id), s.real(w.id));
                    assert!((dot.y - real.y).abs() < 0.22, "{name}, {space:?}: {:?} at {dot}, is at {real}", w.on);
                }
            };
            let walk = |s: &mut Scene, worst: &mut f32| s.walk(12.0, |s| if s.t > 1.0 { *worst = worst.max(s.away()) });
            if how != "walk" {
                for _ in 0..144 {
                    let mut f = pose(how)(&s.p, 1.0);
                    f.pose.hips += Vec3::new(0.010 * (1.7 * s.t).sin(), 0.0, 0.010 * (1.1 * s.t).cos());
                    s.step(&f);
                    if s.t > 1.0 {
                        check(&s, &mut worst);
                    }
                }
            } else {
                walk(&mut s, &mut worst);
            }
            s.stand(1.0);
            walk(&mut s, &mut later);
            s.stand(1.0);
            if worn.len() > 1 {
                assert!(s.dots_off() < 0.15, "{name}, {space:?}, having walked: {}", s.dots_off());
            }
        }
        println!("{name}: at most {worst:.2} m from under the head within a second, {later:.2} walking about");
        assert!(worst < if how == "sit on a chair" { 0.9 } else { 0.75 } && later < 1.15, "{name}: {worst} {later}");
    }
}

/// At rest it costs next to nothing: a frame of it is a small part of a thousandth of a second, even as tests are built.
#[test]
fn it_is_light() {
    let mut s = scene(&STALE, (1.2, Vec3::new(1.0, 0.2, 2.0)));
    s.stand(2.0);
    let f = s.stands();
    s.p.pose(&f);
    let seen = s.seen();
    let run = |s: &mut Scene, seen: &[Seen]| {
        let began = std::time::Instant::now();
        (0..2000).for_each(|_| s.w.step(&Input { seen, hands: [Default::default(); 2], dt: DT }));
        began.elapsed().as_secs_f64() / 2000.0 * 1e6
    };
    let with = run(&mut s, &seen);
    let without = run(&mut s, &seen[..3]);
    println!("a frame with three trackers of another system {with:.1} us, with none {without:.1} us");
    assert!(with - without < 400.0, "{with} {without}");
}

/// Calibrated the day before, and today one of the three trackers is switched on, and lies beside them: it is on nobody, and the leg is their own
/// (the third start of 2026-12-30: a right foot 82 cm beside its person). Put on, it is their foot again.
#[test]
fn one_tracker_of_yesterday_that_lies_there_is_no_foot() {
    let mut s = scene(&STALE, (0.0, Vec3::ZERO));
    s.lined = true;
    s.stand(1.0);
    s.calibrate();
    let kept: Vec<Kept> = s.w.kept().into_iter().collect();
    assert_eq!(kept.len(), 1);
    for lined in [true, false] {
        for lies in [Vec3::new(0.82, 0.05, 0.1), Vec3::new(0.5, 0.74, 0.6)] {
            let mut s = scene(&STALE, (0.0, Vec3::ZERO));
            let (foot, key) = (s.p.worn.pop().unwrap(), 0x5e41 + 12);
            s.p.worn.clear();
            (s.lined, s.lies) = (lined, Some((12, key, lies)));
            s.w.recall(kept.clone());
            for _ in 0..(6.0 / DT) as usize {
                let f = s.stands();
                s.step(&f);
                assert!(s.feet_off() < 0.10, "lined up {lined}, at {lies}: {}", s.feet_off());
            }
            let c = s.w.calibration();
            assert_eq!(c.trackers[0].role, None, "{:?}", c.trackers[0]);
            if lined {
                s.lies = None;
                s.p.worn.push(foot);
                s.stand(1.5);
                assert_eq!(s.roles(), [Some(Role::FootR)]);
                assert!(s.feet_off() < 0.05, "put on: {}", s.feet_off());
            }
        }
    }
}
