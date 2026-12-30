//! A tracker that turns up later: another one for a part whose own will not connect, one that was off, one that lies about. Which part it is on is plain
//! from where it is, and nobody has to calibrate again for it.
mod people;
use orbiters_character::frame::{Frame, Root};
use orbiters_character::glam::{Quat, Vec3};
use orbiters_character::made_up::Build;
use orbiters_character::rig::Part;
use orbiters_character::wear::{How, Input, Known, Pose, Role, Seen, Wearer, What};
use people::*;

const DT: f32 = 1.0 / 72.0;
const TALL: f32 = 1.75;
const HOME: (u64, (f32, Vec3)) = (1, (0.0, Vec3::ZERO));

#[derive(Clone, Copy, PartialEq, Debug)]
enum Does {
    Stands,
    Walks,
}

struct Session {
    p: Person,
    w: Wearer,
    t: f32,
    /// How far they walked, metres.
    way: f32,
    /// Trackers that are on nobody: where, in the room.
    about: Vec<(u32, Vec3)>,
    /// Those the driver has lined up, a bit each.
    lined: u64,
    /// How often a tracker had another part than the moment before.
    changes: usize,
    last: Vec<(u32, Option<Role>)>,
}

impl Session {
    fn new(on: &[Role], (system, space): (u64, (f32, Vec3))) -> Self {
        let mut p = Person::new(Build::HUMAN, TALL);
        for (k, on) in on.iter().enumerate() {
            let turn = k as f32;
            p.wear(10 + k as u32, *on, Quat::from_rotation_y(0.7 + turn) * Quat::from_rotation_x(1.1 * turn), system, space);
        }
        let w = wearer(Build::HUMAN, How { height: Some(TALL), ..How::default() });
        Self { p, w, t: 0.0, way: 0.0, about: vec![], lined: 0, changes: 0, last: vec![] }
    }

    fn frame(&mut self, does: Does) {
        let mut f: Frame = self.p.frame();
        f.pose = orbiters_character::anim::stand::relaxed();
        f.pose.hips += Vec3::new(0.010 * (1.7 * self.t).sin(), 0.0, 0.010 * (1.1 * self.t).cos());
        if does == Does::Walks {
            self.way += 0.7 * DT;
        }
        // Round a circle, ahead; a foot is put down as the other goes on.
        let k = 1.0 / (self.p.rig.unit * self.p.size);
        let at = |way: f32| Root::at(Vec3::new(way.sin(), 0.0, way.cos() - 1.0) * k, way.to_degrees() + 90.0);
        f.root = at(self.way);
        for i in 0..2 {
            const STEP: f32 = 0.6;
            let phase = self.way / STEP + 0.5 * i as f32;
            let (whole, part) = (phase.floor(), phase.fract());
            let go = ((part - 0.5) * 2.0).max(0.0);
            let go = go * go * (3.0 - 2.0 * go);
            f.feet[i] = self.p.ctx.stand(&at((whole + go - 0.5 * i as f32 + 0.25) * STEP))[i];
            f.feet[i].pos.y += 0.10 * (std::f32::consts::PI * go).sin() * k;
        }
        self.p.pose(&f);
        let mut seen = self.p.seen();
        for (id, at) in &self.about {
            let noise = Vec3::new((self.t * 91.0).sin(), (self.t * 77.0).sin(), (self.t * 83.0).sin()) * 0.0004;
            seen.push(Seen { id: *id, key: 0x99 + u64::from(*id), what: What::Tracker, system: 1, pose: Some(Pose::new(*at + noise, Quat::IDENTITY).flipped()), said: None });
        }
        self.w.room(Some(Pose::HERE), self.lined, None);
        self.w.step(&Input { seen: &seen, hands: self.p.hands, dt: DT });
        self.t += DT;
        let now: Vec<(u32, Option<Role>)> = self.w.calibration().trackers.iter().map(|t| (t.id, t.role)).collect();
        self.changes += now.iter().filter(|n| self.last.iter().any(|l| l.0 == n.0 && l.1 != n.1)).count();
        self.last = now;
    }
    fn go(&mut self, does: Does, seconds: f32) {
        (0..(seconds / DT) as usize).for_each(|_| self.frame(does));
    }
    fn calibrate(&mut self) {
        self.w.start_calibrating();
        self.go(Does::Stands, 0.5);
        self.w.finish_calibrating();
        self.go(Does::Stands, 1.0);
        assert_eq!(self.w.calibration().known, Known::Done);
    }
    fn role(&self, id: u32) -> Option<Role> {
        self.w.calibration().trackers.iter().find(|t| t.id == id)?.role
    }
    /// Until it has that part, seconds.
    fn until(&mut self, does: Does, id: u32, role: Role, most: f32) -> f32 {
        let began = self.t;
        while self.role(id) != Some(role) {
            assert!(self.t - began < most, "{id} is {:?} after {most} s", self.role(id));
            self.frame(does);
        }
        self.t - began
    }
    /// Their part and the avatar's, metres and degrees.
    fn off(&self, part: Part) -> (f32, f32) {
        let (a, b) = (self.p.part(part), self.p.rig.part(self.w.skeleton(), part));
        (a.0.distance(b.0), a.1.angle_between(b.1).to_degrees())
    }
    fn another(&mut self, id: u32, on: Role, (system, space): (u64, (f32, Vec3))) {
        self.p.wear(id, on, Quat::from_rotation_y(-1.9) * Quat::from_rotation_z(0.8), system, space);
    }
}

use Role::*;

/// The left foot's will not connect: they put another on. It is their left foot's within two seconds, standing or walking, before a calibration, after
/// one, and with one of another day; of the headset's tracking system or of another that the driver has lined up. No other part is touched.
#[test]
fn another_tracker_on_the_same_foot_is_that_foot() {
    let driver = (2, (0.0, Vec3::ZERO));
    for (of, lined) in [(HOME, 0), (driver, 0xffff_ffff)] {
        for how in ["not calibrated", "calibrated", "of another day"] {
            for does in [Does::Stands, Does::Walks] {
                let name = format!("system {}, {how}, {does:?}", of.0);
                let mut s = Session::new(&[Waist, FootL, FootR], of);
                s.lined = lined;
                s.go(Does::Stands, 2.0);
                if how != "not calibrated" {
                    s.calibrate();
                }
                if how == "of another day" {
                    let kept = s.w.kept().unwrap();
                    let mut p = Session::new(&[Waist, FootL, FootR], of);
                    p.lined = lined;
                    p.w.recall(vec![kept]);
                    p.p.worn[1].lost = true;
                    s = p;
                    s.go(Does::Stands, 2.0);
                    assert_eq!(s.w.calibration().known, Known::Done, "{name}");
                }
                s.p.worn[1].lost = true;
                s.go(does, 4.0);
                let right = s.off(Part::FootR);
                s.another(20, FootL, of);
                let took = s.until(does, 20, FootL, 2.6);
                assert_eq!([10, 11, 12].map(|id| s.role(id)), [Some(Waist), None, Some(FootR)], "{name}");
                s.go(does, 1.0);
                let (at_once, still) = (s.off(Part::FootL), s.off(Part::FootR));
                s.go(Does::Stands, 1.5);
                let then = s.off(Part::FootL);
                println!("{name}: after {took:.1} s, {:.1} cm and {:.0} degrees off, {:.1} cm and {:.0} as they stand; the right one {:.1} and {:.1} cm", at_once.0 * 100.0, at_once.1, then.0 * 100.0, then.1, right.0 * 100.0, still.0 * 100.0);
                assert!(took < 2.0 && at_once.0 < 0.12 && then.0 < 0.05 && then.1 < 20.0, "{name}: {took} s, {at_once:?}, {then:?}");
                assert!(still.0 < right.0.max(0.03) + 0.03, "{name}: the right foot {still:?}, was {right:?}");
                assert_eq!((s.role(20), s.w.calibration().ended), (Some(FootL), 0), "{name}");
            }
        }
    }
}

/// Every part that may have one, alone and two at once.
#[test]
fn any_part_and_two_at_once() {
    let all = [Waist, FootL, FootR, KneeL, KneeR, Chest, ElbowL, ElbowR];
    for gone in [&[Waist][..], &[Chest], &[KneeR], &[ElbowL], &[FootL, FootR], &[Waist, FootR], &[KneeL, KneeR]] {
        for does in [Does::Stands, Does::Walks] {
            let mut s = Session::new(&all, HOME);
            s.go(Does::Stands, 2.0);
            s.calibrate();
            s.p.worn.iter_mut().filter(|w| gone.contains(&w.on)).for_each(|w| w.lost = true);
            s.go(does, 4.0);
            gone.iter().enumerate().for_each(|(k, on)| s.another(30 + k as u32, *on, HOME));
            s.go(does, 2.6);
            for (k, on) in gone.iter().enumerate() {
                assert_eq!(s.role(30 + k as u32), Some(*on), "{gone:?}, {does:?}");
            }
            s.go(Does::Stands, 1.0);
            for (k, on) in all.iter().enumerate() {
                assert_eq!(s.role(10 + k as u32), Some(*on).filter(|on| !gone.contains(on)), "{gone:?}, {does:?}: {on:?}");
            }
            for part in [Part::Hips, Part::FootL, Part::FootR] {
                assert!(s.off(part).0 < 0.07, "{gone:?}, {does:?}: {part:?} {:?}", s.off(part));
            }
            assert_eq!(s.w.calibration().ended, 0);
        }
    }
}

/// On a desk beside them, on the ground a step away, in their hand: on nobody, with a foot and the hips free.
#[test]
fn what_lies_about_or_is_held_is_on_nobody() {
    let mut s = Session::new(&[Waist, FootL, FootR], HOME);
    s.go(Does::Stands, 1.0);
    s.calibrate();
    (s.p.worn[0].lost, s.p.worn[1].lost) = (true, true);
    s.about = vec![(40, Vec3::new(-0.5, 0.74, 0.3)), (41, Vec3::new(-0.55, 0.05, 0.25)), (42, Vec3::new(0.3, 0.92, 0.45))];
    for does in [Does::Stands, Does::Walks, Does::Stands] {
        for _ in 0..(14.0 / DT) as usize {
            s.frame(does);
            assert_eq!([40, 41, 42].map(|id| s.role(id)), [None; 3], "{does:?}, after {} s", s.t);
        }
    }
    // One that is carried about.
    s.about.clear();
    for i in 0..(8.0 / DT) as usize {
        let hand = s.p.bone("Left wrist") + Vec3::new(0.0, -0.05, 0.04);
        s.about = vec![(43, hand)];
        s.frame(Does::Walks);
        assert_eq!(s.role(43), None, "in their hand, frame {i}");
    }
}

/// One that lay by their foot is let go of as they walk away from it.
#[test]
fn what_stays_behind_is_let_go_of() {
    let mut s = Session::new(&[Waist, FootL, FootR], HOME);
    s.go(Does::Stands, 1.0);
    s.calibrate();
    s.p.worn[1].lost = true;
    let foot = s.p.part(Part::FootL).0;
    s.about = vec![(40, Vec3::new(foot.x - 0.02, 0.06, foot.z + 0.08))];
    s.go(Does::Stands, 6.0);
    s.go(Does::Walks, 4.5);
    assert_eq!((s.role(40), s.role(12), s.role(10)), (None, Some(FootR), Some(Waist)));
    // And the foot's own has it, as it was, where it turns up again.
    s.p.worn[1].lost = false;
    s.go(Does::Walks, 1.5);
    assert_eq!(s.role(11), Some(FootL));
    s.go(Does::Stands, 1.0);
    assert!(s.off(Part::FootL).0 < 0.05, "{:?}", s.off(Part::FootL));
}

/// The old one turns up on a desk: the new one stays. It turns up where it was: the part is its again, and stays so however it blinks.
#[test]
fn whose_part_it_was_has_it_again_and_they_take_no_turns() {
    let mut s = Session::new(&[Waist, FootL, FootR], HOME);
    s.go(Does::Stands, 1.0);
    s.calibrate();
    s.p.worn[1].lost = true;
    s.go(Does::Stands, 3.0);
    s.another(20, FootL, HOME);
    s.p.worn[3].mount.at += Vec3::new(0.0, 0.11, -0.02);
    s.until(Does::Stands, 20, FootL, 2.6);
    // On a desk. (Its own number and key, elsewhere.)
    let own = s.p.worn[1];
    s.p.worn[1].on = Waist;
    s.p.worn[1].mount = Pose::new(Vec3::new(1.6, -0.2, 0.4), Quat::IDENTITY);
    s.p.worn[1].lost = false;
    s.go(Does::Stands, 6.0);
    assert_eq!((s.role(20), s.role(11)), (Some(FootL), None));
    // On the foot again, beside the new one.
    s.p.worn[1] = own;
    s.go(Does::Stands, 2.0);
    s.p.worn[1].lost = false;
    s.go(Does::Walks, 4.0);
    assert_eq!((s.role(20), s.role(11)), (None, Some(FootL)));
    s.go(Does::Stands, 1.0);
    assert!(s.off(Part::FootL).0 < 0.05, "{:?}", s.off(Part::FootL));
    // It goes out for a moment, again and again.
    let before = s.changes;
    for _ in 0..10 {
        s.p.worn[1].lost = true;
        s.go(Does::Walks, 0.8);
        s.p.worn[1].lost = false;
        s.go(Does::Walks, 1.5);
    }
    assert_eq!((s.changes, s.role(11)), (before, Some(FootL)));
    // And for longer: the other one helps out, no more often than it must.
    for _ in 0..6 {
        s.p.worn[1].lost = true;
        s.go(Does::Walks, 4.0);
        assert_eq!(s.role(20), Some(FootL));
        s.p.worn[1].lost = false;
        s.go(Does::Walks, 4.0);
    }
    assert!(s.changes - before <= 24, "{}", s.changes - before);
}
