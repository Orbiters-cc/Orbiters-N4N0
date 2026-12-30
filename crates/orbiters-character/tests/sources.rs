//! The body goes by trackers, or by head and hands where those are missing: whatever takes one for the other, and however often, no joint ever jumps,
//! and somebody who leans back in a chair is no reason to.
mod people;
use orbiters_character::frame::Frame;
use orbiters_character::glam::{Quat, Vec3};
use orbiters_character::made_up::Build;
use orbiters_character::rig::Part;
use orbiters_character::wear::{How, Input, Known, Pose, Role, Seen, Wearer};
use people::*;

const DT: f32 = 1.0 / 72.0;
const TALL: f32 = 1.75;
const BONES: [&str; 9] = ["Hips", "Spine", "Chest", "Neck", "Head", "Left knee", "Right knee", "Left ankle", "Right ankle"];

fn how() -> How {
    How { height: Some(TALL), ..How::default() }
}

/// A tracker on the belly and one on each foot, of base stations beside a headset that tracks itself.
fn dressed(space: (f32, Vec3)) -> Person {
    let mut p = Person::new(Build::HUMAN, TALL);
    for (k, on) in [Role::Waist, Role::FootL, Role::FootR].into_iter().enumerate() {
        let k = k as f32;
        p.wear(10 + k as u32, on, Quat::from_rotation_y(0.7 + k) * Quat::from_rotation_x(1.1 * k), 2, space);
    }
    p
}

fn sway(p: &Person, t: f32) -> Frame {
    let mut f = p.frame();
    f.pose = orbiters_character::anim::stand::relaxed();
    f.pose.hips += Vec3::new(0.010 * (1.7 * t).sin(), 0.0, 0.010 * (1.1 * t).cos());
    f
}

/// Low in a chair, the back far back and the legs ahead: `k` of the way there.
fn leans_back(p: &Person, t: f32, k: f32) -> Frame {
    let mut f = sway(p, t);
    f.pose.hips += Vec3::new(0.0, -0.62, 0.0) * k;
    f.pose.pelvis.pitch -= 52.0 * k;
    f.pose = f.pose.gaze(orbiters_character::pose::j(44.0 * k, 0.0, 0.0));
    for foot in &mut f.feet {
        foot.pos += Vec3::new(0.0, 0.0, 0.78) * k;
        foot.roll = -20.0 * k;
    }
    f
}

/// How fast the body's joints go.
#[derive(Default)]
struct Fast {
    was: Option<Vec<(Vec3, Quat)>>,
    /// The most in one frame, against the head: metres and degrees, and where.
    far: (f32, &'static str, f32),
    turn: (f32, &'static str, f32),
    /// The head over the hips at the least, of the trunk's length.
    upright: f32,
}
impl Fast {
    fn new() -> Self {
        Self { upright: 1.0, ..Self::default() }
    }
    fn see(&mut self, w: &Wearer, t: f32) {
        let s = w.skeleton();
        let of = |n: &str| s.find(n).unwrap();
        let head = s.world_pos(of("Head"));
        let now: Vec<(Vec3, Quat)> = BONES.iter().map(|n| (s.world_pos(of(n)) - head, s.world_rot[of(n)])).collect();
        for (k, (a, b)) in now.iter().zip(self.was.iter().flatten()).enumerate() {
            let (far, turn) = (a.0.distance(b.0), a.1.angle_between(b.1).to_degrees());
            if far > self.far.0 {
                self.far = (far, BONES[k], t);
            }
            if turn > self.turn.0 {
                self.turn = (turn, BONES[k], t);
            }
        }
        self.upright = self.upright.min(-now[0].0.y / now[0].0.length());
        self.was = Some(now);
    }
}

struct Scene {
    p: Person,
    w: Wearer,
    t: f32,
    lined: bool,
}
impl Scene {
    fn step(&mut self, f: &Frame) {
        self.p.pose(f);
        let seen: Vec<Seen> = self.p.seen();
        self.w.room(Some(Pose::HERE), if self.lined { 0b111 << 10 } else { 0 }, None);
        self.w.step(&Input { seen: &seen, hands: self.p.hands, dt: DT });
        self.t += DT;
    }
    fn stand(&mut self, seconds: f32) {
        for _ in 0..(seconds / DT) as usize {
            let f = sway(&self.p, self.t);
            self.step(&f);
        }
    }
    fn calibrate(&mut self) {
        self.w.start_calibrating();
        self.stand(0.5);
        self.w.finish_calibrating();
        self.stand(1.5);
        assert_eq!(self.w.calibration().known, Known::Done);
    }
    /// Round in a circle, twice.
    fn walk(&mut self, seconds: f32) {
        let n = (seconds / DT) as usize;
        for i in 0..n {
            let far = i as f32 / n as f32;
            let way = std::f32::consts::TAU * 2.0 * far;
            let ahead = 90.0 * (far * 12.0).min((1.0 - far) * 12.0).min(1.0);
            let mut f = sway(&self.p, self.t);
            f.root = orbiters_character::frame::Root::at(Vec3::new(way.sin(), 0.0, way.cos() - 1.0) * 0.8 / (self.p.rig.unit * self.p.size), way.to_degrees() + ahead);
            f.feet = self.p.ctx.stand(&f.root);
            self.step(&f);
        }
    }
    fn hips_off(&self) -> f32 {
        self.p.part(Part::Hips).0.distance(self.p.rig.part(self.w.skeleton(), Part::Hips).0)
    }
    fn on(&self) -> usize {
        self.w.calibration().trackers.iter().filter(|t| t.role.is_some()).count()
    }
}

fn gently(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// 2026-12-30, in a chair before leaving VR: the body went by its trackers for a moment, by head and hands for the next, and so on, every 0.83 s, and
/// was upside down in between. The trackers were there all along. The hips and feet of somebody who leans back are far from under their head, and that
/// was taken for a line-up by the driver that is gone; the turn their own few steps had told was 3.7 degrees off, which is 2 m where they had gone by the
/// stick since; and so one rule put the trackers under them and the next put them away again. Of whoever had not walked at all the feet were put under
/// the head.
#[test]
fn who_leans_back_in_a_chair_keeps_their_trackers() {
    let mut bad = vec![];
    for lined in [true, false] {
        for (steps, turns, leads, far) in [(0.02, 0.0, 0.0, 0.0), (0.1, 60.0, 8.0, 30.0), (0.1, 15.0, 8.0, 10.0), (0.3, 0.0, 8.0, 30.0), (0.3, 60.0, 0.0, 0.0)] {
            // (Which way round trackers are that nobody has lined up, only whoever walks tells.)
            if !lined && turns == 0.0 {
                continue;
            }
            for pitch in [40.0, 68.0, 80.0] {
                let l = Life { steps, turns, leads, far, pitch, lined, long: 6.0 };
                let (let_go, fast, s, off) = live(&l);
                let (c, on) = (s.w.calibration(), s.on());
                let said = format!("lined {lined}, {steps} m and {turns} degrees about, {far} m by the stick, {pitch} degrees back: let go {} times, hips {off:.2} off, far {:.3?}, turn {:.1?}, upright {:.2}", let_go.len(), fast.far, fast.turn, fast.upright);
                println!("{said}");
                // (Where nobody has lined them up, their place is put right on the way.)
                let holds = let_go.is_empty() && on == 3 && c.known == Known::Done && c.ended == 0;
                if !(holds && off < if lined { 0.12 } else { 0.30 } && fast.far.0 < 0.03 && fast.turn.0 < if lined { 4.0 } else { 9.0 } && fast.upright > 0.1) {
                    bad.push(said);
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
}

/// Trackers that are lost and found several times a second, together or one after the other, by somebody who sits: from one picture to the next no
/// joint goes farther than somebody moves, and the body is never upside down on its way.
#[test]
fn trackers_that_come_and_go_move_no_joint_at_once() {
    let mut bad = vec![];
    for (name, back) in [("upright", 0.0), ("leaning back", 1.0)] {
        for (seen, lost) in [(0.05, 0.05), (0.10, 0.45), (0.30, 0.53), (0.45, 0.6), (0.7, 1.1), (1.5, 1.5)] {
            for apart in [0.0, 0.17] {
                let mut s = Scene { p: dressed((0.0, Vec3::ZERO)), w: wearer(Build::HUMAN, how()), t: 0.0, lined: true };
                s.stand(1.5);
                s.calibrate();
                let sits = |p: &Person, t: f32, k: f32| {
                    if back > 0.0 {
                        return leans_back(p, t, k * 0.8);
                    }
                    let (_, chair) = poses().into_iter().find(|p| p.0 == "sit on a chair").unwrap();
                    chair(p, k)
                };
                let from = s.t;
                while s.t < from + 3.0 {
                    let f = sits(&s.p, s.t, gently((s.t - from) / 1.5));
                    s.step(&f);
                }
                let mut fast = Fast::new();
                let from = s.t;
                while s.t < from + 9.0 {
                    let now = s.t - from;
                    for (k, w) in s.p.worn.iter_mut().enumerate() {
                        let at = now - k as f32 * apart;
                        w.lost = now < 7.0 && at > 0.0 && at % (seen + lost) >= seen;
                    }
                    let f = sits(&s.p, s.t, 1.0);
                    s.step(&f);
                    fast.see(&s.w, now);
                }
                let said = format!("{name}, {seen} s and {lost} s, {apart} apart: far {:.3?}, turn {:.1?}, upright {:.2}, {} on, hips {:.3} off", fast.far, fast.turn, fast.upright, s.on(), s.hips_off());
                println!("{said}");
                // Never upside down; and once they are there again for good, it goes by them again.
                if !(fast.far.0 < 0.045 && fast.turn.0 < 9.0 && fast.upright > 0.1 && s.on() == 3 && s.hips_off() < 0.08) {
                    bad.push(said);
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
}

/// Somebody who stands for a while and steps about a little, sits, goes far by the stick, and then leans back. What the trackers' own system is taken for
/// is told by all that.
struct Life {
    /// How far they step about, metres, and how much they turn, degrees.
    steps: f32,
    turns: f32,
    /// How far their head is ahead of their hips as they step.
    leads: f32,
    far: f32,
    pitch: f32,
    lined: bool,
    long: f32,
}
fn live(l: &Life) -> (Vec<(f32, bool)>, Fast, Scene, f32) {
    let space = if l.lined { (0.0, Vec3::ZERO) } else { (0.35, Vec3::new(0.6, 0.0, -0.4)) };
    let mut s = Scene { p: dressed(space), w: wearer(Build::HUMAN, how()), t: 0.0, lined: l.lined };
    s.stand(1.5);
    s.calibrate();
    let u = s.p.rig.unit * s.p.size;
    let from = s.t;
    while s.t < from + 20.0 {
        let t = s.t - from;
        let mut f = sway(&s.p, s.t);
        let at = Vec3::new((0.9 * t).sin(), 0.0, (0.63 * t).sin()) * l.steps;
        f.root = orbiters_character::frame::Root::at(at / u, l.turns * (0.5 * t).sin());
        f.feet = s.p.ctx.stand(&f.root);
        f.pose = f.pose.torso(orbiters_character::pose::j(l.leads * (0.5 + 0.5 * (0.9 * t).cos()), 0.0, l.leads * (0.63 * t).cos()));
        s.step(&f);
    }
    s.stand(0.5);
    let from = s.t;
    let (sits, rides) = (1.5, l.far / 5.0 + 0.1);
    let mut fast = Fast::new();
    let mut turns = vec![];
    let mut was = true;
    let mut off = 0.0f32;
    while s.t < from + sits + rides + l.long {
        let now = s.t - from;
        let (low, k) = (gently(now / sits), gently((now - sits - rides) / 1.6));
        let mut f = sway(&s.p, s.t);
        f.root = orbiters_character::frame::Root::at(Vec3::X * l.far * gently((now - sits) / rides) / u, 0.0);
        f.feet = s.p.ctx.stand(&f.root);
        f.pose.hips += Vec3::new(0.0, -0.44 * low - 0.30 * k, -0.30 * (low - k));
        f.pose.pelvis.pitch -= l.pitch * k;
        f.pose = f.pose.gaze(orbiters_character::pose::j(l.pitch * 0.75 * k, 0.0, 0.0));
        for foot in &mut f.feet {
            foot.pos += Vec3::new(0.0, 0.0, 0.16 * (low - k) + 1.05 * k);
            foot.roll = -20.0 * k;
        }
        s.step(&f);
        if now > sits + rides {
            fast.see(&s.w, now - sits - rides);
            off = off.max(s.hips_off());
        }
        let on = s.w.tracked();
        if on != was {
            turns.push((now - sits - rides, on));
            was = on;
        }
    }
    (turns, fast, s, off)
}

/// The next start of SteamVR, the headset put on by somebody who sits already: their last calibration is there at once, and so is their height.
#[test]
fn the_last_calibration_is_there_at_the_next_start() {
    let mut s = Scene { p: dressed((0.0, Vec3::ZERO)), w: wearer(Build::HUMAN, how()), t: 0.0, lined: true };
    s.stand(2.0);
    s.calibrate();
    s.walk(8.0);
    let kept = s.w.kept().unwrap();
    // (VRChat was told a height 3 cm off, which their headset has put right the day before.)
    for height in [Some(TALL), Some(TALL - 0.03), None] {
        let mut w = wearer(Build::HUMAN, How { height, ..How::default() });
        w.recall(vec![kept.clone()]);
        let mut s = Scene { p: dressed((0.0, Vec3::ZERO)), w, t: 0.0, lined: true };
        let (_, chair) = poses().into_iter().find(|p| p.0 == "sit on a chair").unwrap();
        for _ in 0..(1.0 / DT) as usize {
            let f = chair(&s.p, 1.0);
            s.step(&f);
        }
        let c = s.w.calibration().clone();
        println!("{height:?}: hips {:.3} off, {:?}, {} on", s.hips_off(), c.known, s.on());
        assert!(c.known == Known::Done && c.finished == 0 && s.on() == 3, "{height:?}: {c:?}");
        assert!(s.hips_off() < 0.05, "{height:?}: {}", s.hips_off());
    }
}
