//! A tracker that SteamVR has is where the body is, however fast it goes and whatever goes under it: a leg that is kicked, and somebody who walks and
//! turns by their stick (the owner, 2026-12-30: "If I move my leg too fast, the avatar loses its tracking until it's slow again").
mod people;
use orbiters_character::frame::Frame;
use orbiters_character::glam::{Quat, Vec3};
use orbiters_character::made_up::Build;
use orbiters_character::wear::{How, Input, Known, Pose, Role, Seen, Wearer};
use people::*;
use std::f32::consts::TAU;

const DT: f32 = 1.0 / 72.0;
const TALL: f32 = 1.75;
const FEET: [&str; 2] = ["Left ankle", "Right ankle"];

/// How the frames come.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Frames {
    Even,
    /// Each place is of some milliseconds sooner or later than its frame.
    Uneven,
    /// Every seventh takes twice as long.
    Missed,
}

struct Scene {
    p: Person,
    w: Wearer,
    t: f32,
    n: u32,
    frames: Frames,
    /// The standing universe in the space the headset is tracked in, as the poses have it, and as it was read just before.
    ground: Pose,
    read: Pose,
    /// Where each ankle is on its tracker.
    sits: [Vec3; 2],
}

impl Scene {
    fn new(on: &[Role], frames: Frames) -> Self {
        let mut p = Person::new(Build::HUMAN, TALL);
        for (k, on) in on.iter().enumerate() {
            p.wear(10 + k as u32, *on, Quat::from_rotation_y(0.7 + k as f32) * Quat::from_rotation_x(1.1 * k as f32), 2, (0.0, Vec3::ZERO));
        }
        let w = wearer(Build::HUMAN, How { height: Some(TALL), ..How::default() });
        let mut s = Self { p, w, t: 0.0, n: 0, frames, ground: Pose::HERE, read: Pose::HERE, sits: [Vec3::ZERO; 2] };
        for i in 0..240 {
            if i == 80 {
                s.w.start_calibrating();
            }
            if i == 120 {
                s.w.finish_calibrating();
            }
            s.step(|p, _| stands(p));
        }
        assert_eq!(s.w.calibration().known, Known::Done);
        s.sits = [0, 1].map(|k| s.tracker(k).inverse().of(Pose::new(s.ankle(k), Quat::IDENTITY)).at);
        s
    }

    /// The tracker of this foot, where SteamVR has it.
    fn tracker(&self, k: usize) -> Pose {
        let on = [Role::FootL, Role::FootR][k];
        self.ground.inverse().of(self.p.tracker(self.p.worn.iter().find(|w| w.on == on).unwrap()))
    }
    fn ankle(&self, k: usize) -> Vec3 {
        let s = self.w.skeleton();
        s.world_pos(s.find(FEET[k]).unwrap())
    }
    /// The right one's way there, and the ankle's height: what a failure needs.
    fn how_off(&self) -> (Vec3, f32) {
        let at = self.tracker(1).of(Pose::new(self.sits[1], Quat::IDENTITY)).at;
        (self.ankle(1) - at, at.y)
    }
    /// How far each foot is from its tracker's place for it.
    fn off(&self) -> f32 {
        [0, 1].map(|k| self.tracker(k).of(Pose::new(self.sits[k], Quat::IDENTITY)).at.distance(self.ankle(k))).into_iter().fold(0.0, f32::max)
    }

    fn step(&mut self, moves: impl Fn(&Person, f32) -> Frame) -> f32 {
        self.n += 1;
        let long = if self.frames == Frames::Missed && self.n % 7 == 0 { 2.0 * DT } else { DT };
        self.t += long;
        let late = if self.frames == Frames::Uneven { 0.004 * [0.0, 1.0, -1.0, 0.5, -0.7][self.n as usize % 5] } else { 0.0 };
        let f = moves(&self.p, self.t + late);
        self.p.pose(&f);
        let back = self.ground.inverse();
        let mut seen: Vec<Seen> = self.p.seen();
        for s in &mut seen {
            s.pose = s.pose.map(|q| back.of(q.flipped()).flipped());
        }
        self.w.room(Some(self.read.flipped()), 0b11111 << 10, None);
        self.w.step(&Input { seen: &seen, hands: self.p.hands, dt: long });
        long
    }
}

fn stands(p: &Person) -> Frame {
    let mut f = p.frame();
    f.pose = orbiters_character::anim::stand::relaxed();
    f
}

/// One kick after the other, out of the hip, 6 m/s at the fastest, the foot flung at its end.
/// (Or as far and slower, by `rate`. The leg is not stretched to its end: there the avatar's is two centimetres short of it, at any speed.)
fn kicks(p: &Person, t: f32, aside: bool, rate: f32) -> Frame {
    let mut f = stands(p);
    let (long, turns) = (0.90, rate * t);
    let a = 0.6 * (1.0 - turns.cos());
    let (out, up) = (long * a.sin(), 0.98 - 0.98 * a.cos());
    f.feet[1].pos += if aside { Vec3::new(out, up, 0.0) } else { Vec3::new(0.0, up, out) };
    f.feet[1].roll = -40.0 * (0.5 - 0.5 * (2.0 * turns).cos()).powi(4);
    f
}

const WAIST_AND_FEET: &[Role] = &[Role::Waist, Role::FootL, Role::FootR];
const WITH_KNEES: &[Role] = &[Role::Waist, Role::FootL, Role::FootR, Role::KneeL, Role::KneeR];

#[test]
fn a_kicked_foot_is_where_its_tracker_is() {
    let mut bad = vec![];
    for on in [WAIST_AND_FEET, WITH_KNEES, &WAIST_AND_FEET[1..]] {
        for frames in [Frames::Even, Frames::Uneven, Frames::Missed] {
            for aside in [false, true] {
                let mut s = Scene::new(on, frames);
                let mut slow = 0.0f32;
                let from = s.t;
                while s.t < from + 4.0 {
                    s.step(|p, t| kicks(p, (t - from).max(0.0), aside, 1.6));
                    slow = slow.max(s.off());
                }
                (0..100).for_each(|_| _ = s.step(|p, _| stands(p)));
                // (It begins with the leg down.)
                let from = s.t;
                let (mut off, mut fast, mut was) = ((0.0f32, 0.0, (Vec3::ZERO, 0.0)), 0.0f32, s.tracker(1).at);
                while s.t < from + 3.0 {
                    let long = s.step(|p, t| kicks(p, (t - from).max(0.0), aside, 11.5));
                    let at = s.tracker(1).at;
                    fast = fast.max(at.distance(was) / long);
                    was = at;
                    if s.off() > off.0 {
                        off = (s.off(), s.t - from, s.how_off());
                    }
                }
                let said = format!("{} trackers, {frames:?} frames, aside {aside}: {fast:.1} m/s, {:.4} m off at most, at {:.2} s: {:.3?}; {slow:.4} m slowly", on.len(), off.0, off.1, off.2);
                println!("{said}");
                assert!(fast > 5.5, "{said}");
                if off.0 > 0.02 || off.0 > slow + 0.005 {
                    bad.push(said);
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
}

/// They run, turn smoothly and in steps, and come to rest, by the stick, and move their feet all the while. The play space goes on whenever whoever moves
/// it does: not at all in one frame, and twice in the next.
#[test]
fn feet_go_along_with_who_walks_by_the_stick() {
    let mut bad = vec![];
    for (name, speed, turns, steps) in [("walking", 2.0, 0.0, 0.0), ("running", 4.0, 0.0, 0.0), ("turning", 0.0, 200.0, 0.0), ("turning by steps", 0.0, 0.0, 30.0), ("running and turning", 4.0, 200.0, 0.0), ("running and turning by steps", 4.0, 0.0, 45.0)] {
        // (Read just before the poses, the play space may be older than they are.)
        for old in [false, true] {
            let mut s = Scene::new(WAIST_AND_FEET, Frames::Even);
            let from = s.t;
            let mut off = (0.0f32, 0.0);
            let mut went = 0.0f32;
            while s.t < from + 4.0 {
                let now = s.t - from;
                s.read = s.ground;
                for _ in 0..[1, 1, 0, 2, 1, 2, 0, 1, 1, 0, 0, 3][s.n as usize % 12] {
                    // It starts and stands every 0.8 s.
                    let pushed = now % 1.0 < 0.8;
                    let way = Quat::from_rotation_y(0.7 * now) * Vec3::Z * if pushed { speed * DT } else { 0.0 };
                    let turn = if pushed { turns * DT } else { 0.0 } + if s.n % 24 == 3 { steps } else { 0.0 };
                    let about = s.p.eyes().with_y(0.0);
                    let by = Quat::from_rotation_y(turn.to_radians());
                    s.ground = Pose::new(about + by * (s.ground.at - about) + way, by * s.ground.turn);
                    went += way.length();
                }
                if !old {
                    s.read = s.ground;
                }
                s.step(|p, t| {
                    let mut f = stands(p);
                    let k = (0.9 * TAU * (t - from)).sin();
                    f.feet[0].pos += Vec3::new(0.0, 0.08 * k.max(0.0), 0.12 * k);
                    f.feet[1].pos += Vec3::new(0.0, 0.08 * (-k).max(0.0), -0.12 * k);
                    f
                });
                if s.off() > off.0 {
                    off = (s.off(), now);
                }
            }
            let said = format!("{name}, the play space {}: {went:.1} m, {:.3} m off at most, at {:.2} s", if old { "read before" } else { "read with it" }, off.0, off.1);
            println!("{said}");
            if off.0 > 0.02 {
                bad.push(said);
            }
        }
    }
    assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
}

/// While the avatar is simply worn, the outlines are the trackers' alone: no head, no hands, and none for one that is lost.
#[test]
fn the_outlines_are_of_the_trackers_that_are_there() {
    let mut s = Scene::new(WITH_KNEES, Frames::Even);
    let mut points = vec![];
    s.w.outlines(&mut points);
    assert!(points.len() == WITH_KNEES.len() && points.iter().all(|p| p.outline && !p.head), "{points:?}");
    s.p.worn.pop();
    // (One that blinks keeps its own.)
    (0..150).for_each(|_| _ = s.step(|p, _| stands(p)));
    s.w.outlines(&mut points);
    assert_eq!(points.len(), WITH_KNEES.len() - 1);
}
