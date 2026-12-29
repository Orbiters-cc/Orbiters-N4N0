//! Made-up people of any height, with trackers mounted any way and in any space: how far the worn body is from theirs, in centimetres
//! and degrees.
mod people;
use orbiters_character::frame::{Frame, Root};
use orbiters_character::glam::{Quat, Vec3};
use orbiters_character::made_up::Build;
use orbiters_character::pose::{Arm, j};
use orbiters_character::rig::Part;
use orbiters_character::wear::{How, Known, Lock, Measure, Role, Wearer};
use people::*;

const DT: f32 = 1.0 / 72.0;

/// The parts of a story: (name, from, to), seconds.
const STORY: [(&str, f32, f32); 8] =
    [("stand", 1.0, 3.0), ("walk", 3.0, 6.0), ("turn", 6.0, 8.5), ("walk back", 8.5, 11.5), ("crouch", 12.0, 14.5), ("lean", 15.0, 17.0), ("leg up", 17.5, 19.5), ("sit", 21.9, 23.0)];
const END: f32 = 23.0;

fn ramp(t: f32, a: f32, b: f32, c: f32, d: f32) -> f32 {
    let s = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    s((t - a) / (b - a)) * (1.0 - s((t - c) / (d - c)))
}

/// Somebody stands, walks a few steps, turns round, walks back, crouches, bends, lifts a leg and sits down on the floor.
fn story(p: &Person, t: f32) -> Frame {
    let u = p.rig.unit * p.size;
    let mut f = p.frame();
    let walked = 1.5 * ramp(t, 3.2, 5.8, 8.7, 11.3);
    let yaw = 180.0 * ramp(t, 6.2, 8.2, 1e3, 1e3 + 1.0);
    // Nobody stands like a post.
    let sway = Vec3::new(0.009 * (1.7 * t).sin(), 0.0, 0.011 * (1.1 * t + 0.7).sin());
    f.root = Root::at(Vec3::new(0.3 * walked, 0.0, walked) / u, yaw);
    f.feet = p.ctx.stand(&f.root);
    f.root.pos += sway / u;
    let steps = (std::f32::consts::TAU * 1.0 * t).sin() * (ramp(t, 3.3, 3.8, 5.3, 5.7) + ramp(t, 6.3, 6.7, 7.8, 8.1) + ramp(t, 8.8, 9.3, 10.8, 11.2));
    f.feet[0].pos.y += 0.06 * steps.max(0.0);
    f.feet[1].pos.y += 0.06 * (-steps).max(0.0);
    f.feet[0].roll = 14.0 * steps.max(0.0);
    f.feet[1].roll = 14.0 * (-steps).max(0.0);
    let mut pose = orbiters_character::anim::stand::relaxed();
    let arm = |fwd, side, elbow| Arm { fwd, side, elbow, forearm: 20.0, twist: 10.0, ..Arm::default() };
    // Holding the controllers up a little, then more.
    let up = ramp(t, 1.6, 2.4, 1e3, 1e3 + 1.0);
    pose = pose.arms(pose.arm_l.mix(arm(15.0, 8.0, 80.0), 0.7 * up));
    let (crouch, lean, leg, sit) = (ramp(t, 11.6, 12.6, 13.9, 14.7), ramp(t, 14.8, 15.6, 16.6, 17.3), ramp(t, 17.4, 18.0, 19.1, 19.7), ramp(t, 19.8, 21.2, 1e3, 1e3 + 1.0));
    pose = pose.torso(j(24.0 * crouch + 34.0 * lean + 12.0 * sit, 0.0, 0.0)).gaze(j(-22.0 * crouch - 10.0 * lean - 6.0 * sit, 0.0, 0.0));
    pose.pelvis.pitch += 14.0 * crouch + 34.0 * lean - 14.0 * sit;
    pose.hips += Vec3::new(0.0, -0.45, -0.20) * crouch + Vec3::new(0.0, -0.03, -0.17) * lean + Vec3::new(0.0, -0.84, -0.35) * sit + Vec3::new(-0.08, 0.0, 0.0) * leg;
    let ahead = Quat::from_rotation_y(yaw.to_radians());
    f.feet[1].pos += ahead * Vec3::new(0.0, 0.42, 0.30) * leg;
    f.feet[1].roll += 25.0 * leg;
    for (i, foot) in f.feet.iter_mut().enumerate() {
        foot.pos += ahead * Vec3::new(if i == 0 { -0.05 } else { 0.05 }, 0.0, 0.18) * sit;
    }
    pose = pose.arms(pose.arm_l.mix(arm(50.0, 12.0, 60.0), crouch.max(lean).max(sit) * 0.7));
    f.pose = pose;
    f
}

#[derive(Clone, Copy, Debug, Default)]
struct Off {
    hips: f32,
    hips_turn: f32,
    chest_turn: f32,
    feet: f32,
    feet_turn: f32,
    knees: f32,
    elbows: f32,
    hands: f32,
}
impl Off {
    fn each(&self) -> [f32; 8] {
        [self.hips, self.hips_turn, self.chest_turn, self.feet, self.feet_turn, self.knees, self.elbows, self.hands]
    }
    fn most(self, o: Self) -> Self {
        let m = f32::max;
        Self {
            hips: m(self.hips, o.hips),
            hips_turn: m(self.hips_turn, o.hips_turn),
            chest_turn: m(self.chest_turn, o.chest_turn),
            feet: m(self.feet, o.feet),
            feet_turn: m(self.feet_turn, o.feet_turn),
            knees: m(self.knees, o.knees),
            elbows: m(self.elbows, o.elbows),
            hands: m(self.hands, o.hands),
        }
    }
}

/// How far the worn body is from the person's, centimetres and degrees; the worse of left and right.
fn off(p: &Person, w: &Wearer) -> Off {
    let s = w.skeleton();
    let of = |q: Part| {
        let (a, b) = (p.part(q), p.rig.part(s, q));
        ((a.0 - b.0).length() * 100.0, a.1.angle_between(b.1).to_degrees())
    };
    let bone = |n: &str| (p.bone(n) - s.world_pos(s.find(n).unwrap())).length() * 100.0;
    let two = |a: &str, b: &str| bone(a).max(bone(b));
    Off {
        hips: of(Part::Hips).0,
        hips_turn: of(Part::Hips).1,
        chest_turn: of(Part::UpperChest).1,
        feet: of(Part::FootL).0.max(of(Part::FootR).0),
        feet_turn: of(Part::FootL).1.max(of(Part::FootR).1),
        knees: two("Left knee", "Right knee"),
        elbows: two("Left elbow", "Right elbow"),
        hands: two("Left wrist", "Right wrist"),
    }
}

struct Told {
    parts: Vec<(&'static str, Off)>,
    /// The farthest a joint went in a frame beyond what the person's own went and a quick step takes (3.5 m/s), centimetres.
    jump: f32,
    known: Known,
    roles: Vec<(u32, Option<Role>)>,
}

const JOINTS: [&str; 8] = ["Hips", "Chest", "Left knee", "Right knee", "Left ankle", "Right ankle", "Left elbow", "Right elbow"];

fn tell(p: &mut Person, w: &mut Wearer, from: f32, each: impl FnMut(&mut Person, &mut Wearer, f32)) -> Told {
    tell_at(p, w, from, DT, each)
}
fn tell_at(p: &mut Person, w: &mut Wearer, from: f32, dt: f32, mut each: impl FnMut(&mut Person, &mut Wearer, f32)) -> Told {
    let mut parts: Vec<(&'static str, Off)> = STORY.iter().map(|s| (s.0, Off::default())).collect();
    let mut before: Option<[(Vec3, Vec3); 8]> = None;
    let mut jump = 0.0f32;
    let mut t = 0.0;
    while t < END {
        each(p, w, t);
        let f = story(p, t);
        p.step(w, &f, dt);
        let now = JOINTS.map(|n| (p.bone(n), w.skeleton().world_pos(w.skeleton().find(n).unwrap())));
        if let Some(b) = before.filter(|_| t > from) {
            for (a, b) in now.iter().zip(b) {
                jump = jump.max(((a.1 - b.1).length() - (a.0 - b.0).length() - 3.5 * dt) * 100.0);
            }
        }
        before = Some(now);
        if t >= from {
            for (s, (_, o)) in STORY.iter().zip(&mut parts) {
                if t >= s.1 && t < s.2 {
                    let now = off(p, w);
                    *o = o.most(now);
                }
            }
        }
        t += dt;
    }
    let c = w.calibration();
    Told { parts, jump, known: c.known, roles: c.trackers.iter().map(|t| (t.id, t.role)).collect() }
}

/// Asserts that nowhere in these parts of the story it is further off than this.
fn within(name: &str, t: &Told, parts: &[&str], most: Off) {
    show(name, t);
    for (n, o) in t.parts.iter().filter(|p| parts.contains(&p.0)) {
        for (what, (is, most)) in WHAT.iter().zip(o.each().into_iter().zip(most.each())) {
            assert!(is <= most, "{name}, {n}: {what} {is:.1}, at most {most}");
        }
    }
}
const WHAT: [&str; 8] = ["hips", "hips' turn", "chest's turn", "feet", "feet's turn", "knees", "elbows", "hands"];
const ALL: [&str; 8] = ["stand", "walk", "turn", "walk back", "crouch", "lean", "leg up", "sit"];
/// Once they have turned round, and before.
const LATER: [&str; 5] = ["walk back", "crouch", "lean", "leg up", "sit"];
const FIRST: [&str; 3] = ["stand", "walk", "turn"];

/// What waist and feet tell, for somebody of any height: centimetres and degrees.
const SIX: Off = Off { hips: 2.5, hips_turn: 0.3, chest_turn: 3.5, feet: 2.5, feet_turn: 1.5, knees: 6.5, elbows: 5.0, hands: 0.3 };
/// The same from a space of their own, once that is lined up by how they moved; and while it is only by how they stood.
const APART: Off = Off { hips: 6.5, hips_turn: 0.3, chest_turn: 9.0, feet: 5.5, feet_turn: 1.5, knees: 7.5, elbows: 5.0, hands: 0.3 };
const NOT_YET: Off = Off { hips: 9.5, hips_turn: 0.3, chest_turn: 13.0, feet: 12.0, feet_turn: 1.5, knees: 15.0, elbows: 8.5, hands: 0.3 };
/// Head and hands alone: what nothing tells is guessed, so long as it is a body that could stand so.
fn guessed(t: &Told, name: &str) {
    let any = 1e3;
    let upright = Off { hips: 8.0, hips_turn: 50.0, chest_turn: 20.0, feet: 30.0, feet_turn: any, knees: 32.0, elbows: 11.0, hands: 1.0 };
    within(name, t, &ALL[..4], upright);
    within(name, t, &["crouch"], Off { hips: 20.0, hips_turn: 20.0, chest_turn: 25.0, feet: 15.0, feet_turn: 25.0, knees: 25.0, elbows: 8.0, hands: 0.3 });
    within(name, t, &["lean"], Off { hips: 25.0, hips_turn: 15.0, chest_turn: 32.0, feet: 22.0, feet_turn: 30.0, knees: 34.0, elbows: 8.0, hands: 0.3 });
    within(name, t, &["leg up"], Off { hips: 8.0, hips_turn: 8.0, chest_turn: 10.0, feet: any, feet_turn: any, knees: any, elbows: 8.0, hands: 0.3 });
    within(name, t, &["sit"], Off { hips: 16.0, hips_turn: 30.0, chest_turn: 20.0, feet: 25.0, feet_turn: 45.0, knees: 25.0, elbows: 8.0, hands: 0.3 });
    assert!(t.jump < 2.5, "{name}: {}", t.jump);
}

fn show(name: &str, t: &Told) {
    println!("{name}: {:?}, jump {:.1} cm, {:?}", t.known, t.jump, t.roles);
    println!("  {:<10} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6}", "", "hips", "h.deg", "c.deg", "feet", "f.deg", "knees", "elbows", "hands");
    for (n, o) in &t.parts {
        println!("  {n:<10} {}", o.each().map(|v| format!("{v:>6.1}")).join(" "));
    }
}

/// Any way round, the same for the same number.
fn any_way(k: u32) -> Quat {
    let k = k as f32;
    Quat::from_scaled_axis(Vec3::new((k * 1.7).sin(), (k * 2.3).cos(), (k * 3.1).sin()) * 2.6)
}

const FULL: [Role; 8] = [Role::Waist, Role::FootL, Role::FootR, Role::Chest, Role::KneeL, Role::KneeR, Role::ElbowL, Role::ElbowR];

fn dressed(height: f32, trackers: usize, space: (f32, Vec3)) -> Person {
    let mut p = Person::new(Build::HUMAN, height);
    let system = if space == (0.0, Vec3::ZERO) { 1 } else { 2 };
    for (i, r) in FULL.into_iter().take(trackers).enumerate() {
        p.wear(10 + i as u32, r, any_way(i as u32 + (height * 100.0) as u32), system, space);
    }
    p
}

fn right_roles(p: &Person, t: &Told) -> bool {
    p.worn.iter().all(|w| t.roles.iter().any(|r| r.0 == w.id && r.1 == Some(w.on)))
}

#[test]
fn head_and_hands_alone() {
    for height in [1.5, 1.75, 1.95] {
        let mut p = dressed(height, 0, (0.0, Vec3::ZERO));
        let mut w = wearer(Build::HUMAN, How { height: Some(height), ..How::default() });
        let t = tell(&mut p, &mut w, 0.5, |_, _, _| {});
        guessed(&t, &format!("3 points, {height}"));
    }
}

#[test]
fn trackers_in_the_headsets_own_space() {
    for (height, n) in [(1.5, 3), (1.75, 1), (1.75, 3), (1.95, 3), (1.75, 5), (1.75, 7), (1.6, 8), (1.9, 8)] {
        let mut p = dressed(height, n, (0.0, Vec3::ZERO));
        let mut w = wearer(Build::HUMAN, How { height: Some(height), ..How::default() });
        let t = tell(&mut p, &mut w, 2.0, |_, _, _| {});
        let name = format!("{} points, {height}", 3 + n);
        assert!(right_roles(&p, &t), "{name}: {:?}", t.roles);
        // One on the waist alone says nothing of the feet; one on the chest and the elbows says those better.
        let most = match n {
            1 => Off { feet: 1e3, feet_turn: 1e3, knees: 1e3, ..SIX },
            8 => Off { chest_turn: 1.5, elbows: 3.0, ..SIX },
            _ => SIX,
        };
        within(&name, &t, &ALL, most);
        assert!(t.jump < 0.5, "{name}: {}", t.jump);
    }
}

#[test]
fn trackers_in_another_space() {
    for (height, n, turned, shift) in [
        (1.75, 3, 0.4, Vec3::new(0.5, 0.0, -0.8)),
        (1.75, 3, 2.7, Vec3::new(-2.0, 1.0, 1.4)),
        (1.55, 3, -1.6, Vec3::new(1.0, -1.0, 3.0)),
        (1.9, 5, 3.1, Vec3::new(0.0, 0.6, 0.0)),
        (1.75, 8, -2.2, Vec3::new(4.0, -0.7, 1.0)),
        (1.75, 1, 1.3, Vec3::new(1.0, 1.0, 1.0)),
    ] {
        let mut p = dressed(height, n, (turned, shift));
        let mut w = wearer(Build::HUMAN, How { height: Some(height), ..How::default() });
        let t = tell(&mut p, &mut w, 2.0, |_, _, _| {});
        let name = format!("{} points, {height}, turned {turned}, shifted {shift}", 3 + n);
        assert!(right_roles(&p, &t), "{name}: {:?}", t.roles);
        let feet = |o: Off| if n == 1 { Off { feet: 1e3, feet_turn: 1e3, knees: 1e3, ..o } } else { o };
        within(&name, &t, &FIRST, feet(NOT_YET));
        within(&name, &t, &LATER, feet(APART));
        assert!(t.jump < 0.5, "{name}: {}", t.jump);
    }
}

/// Lined up already by something else, a little off as those are: nothing of it is changed.
#[test]
fn spaces_that_agree_are_left_alone() {
    for (turned, shift) in [(0.0, Vec3::new(1e-4, 0.0, 0.0)), (0.03, Vec3::new(0.01, 0.01, -0.02))] {
        let mut p = dressed(1.75, 3, (turned, shift));
        let mut w = wearer(Build::HUMAN, How { height: Some(1.75), ..How::default() });
        let t = tell(&mut p, &mut w, 2.0, |_, _, _| {});
        let name = format!("lined up before, {turned}");
        // (What it is off by stays, and so may the hips be turned by as much.)
        within(&name, &t, &ALL, if turned == 0.0 { SIX } else { Off { hips_turn: turned.to_degrees(), ..NOT_YET } });
        assert!(t.jump < 0.5 && right_roles(&p, &t));
        // Where it draws them is exactly where they were told to be.
        let seen = p.seen();
        for (told, s) in w.calibration().trackers.iter().zip(&seen[3..]) {
            let at = s.pose.unwrap().flipped().at;
            assert!(told.at.at.distance(at) < 2e-3, "{:?} {at}", told.at.at);
        }
    }
}

/// Stands with a straight back and pulls both triggers: from then on it is theirs, whatever way the trackers are mounted.
#[test]
fn calibrated_by_the_person() {
    for (height, n, space) in [(1.75, 3, (0.0, Vec3::ZERO)), (1.6, 8, (0.0, Vec3::ZERO)), (1.85, 3, (2.0, Vec3::new(1.0, 0.8, -1.0)))] {
        let mut p = dressed(height, n, space);
        let mut w = wearer(Build::HUMAN, How { height: Some(height), ..How::default() });
        let t = tell(&mut p, &mut w, 2.0, |p, w, t| {
            if (t - 0.5).abs() < DT * 0.5 {
                w.start_calibrating();
            }
            for h in &mut p.hands {
                h.trigger = if (1.2..1.5).contains(&t) { 1.0 } else { 0.0 };
            }
            if (0.6..1.2).contains(&t) {
                assert_eq!(w.calibration().known, Known::Calibrating);
                // Each is shown with the part it is taken for: near it, where they stand with a straight back.
                assert!(w.calibration().trackers.iter().all(|t| t.role.is_none() == t.part.is_none()));
                assert!(space.0 != 0.0 || w.calibration().trackers.iter().filter_map(|t| Some((t.part? - t.at.at).length())).all(|off| off < 0.3), "{:?}", w.calibration());
            }
        });
        let name = format!("calibrated, {} points, {height}", 3 + n);
        if space.0 == 0.0 {
            within(&name, &t, &ALL, SIX);
        } else {
            within(&name, &t, &FIRST, NOT_YET);
            within(&name, &t, &LATER, APART);
        }
        assert!(t.jump < 0.5 && right_roles(&p, &t), "{name}: {} {:?}", t.jump, t.roles);
        assert_eq!(t.known, Known::Done);
    }
}

/// A tracker goes and comes back while they walk; a controller too. The body never leaps.
#[test]
fn lost_and_found() {
    let mut p = dressed(1.75, 3, (0.0, Vec3::ZERO));
    let mut w = wearer(Build::HUMAN, How { height: Some(1.75), ..How::default() });
    let t = tell(&mut p, &mut w, 2.0, |p, _, t| {
        p.worn[1].lost = (4.0..4.8).contains(&t) || (13.0..14.0).contains(&t);
        p.worn[0].lost = (7.0..7.3).contains(&t);
        p.hands_lost[0] = (10.0..10.8).contains(&t);
    });
    within("lost and found", &t, &["stand", "lean", "leg up", "sit"], SIX);
    within("lost and found", &t, &["walk", "turn", "walk back", "crouch"], Off { hips: 3.0, hips_turn: 12.0, chest_turn: 7.0, feet: 22.0, feet_turn: 25.0, knees: 22.0, elbows: 18.0, hands: 30.0 });
    assert!(t.jump < 0.5 && right_roles(&p, &t), "{}", t.jump);
}

/// One lies on the desk beside them, one is a camera: neither is on the body, and the rest are who they are.
#[test]
fn what_lies_on_a_desk_is_on_nobody() {
    for beside in [Vec3::new(0.35, 0.78, 0.35), Vec3::new(0.10, 0.95, 0.30), Vec3::new(-0.9, 0.0, 0.4)] {
        let mut p = dressed(1.75, 3, (0.0, Vec3::ZERO));
        let mut w = wearer(Build::HUMAN, How { height: Some(1.75), ..How::default() });
        let mut t = 0.0;
        while t < 8.0 {
            let f = story(&p, t);
            p.pose(&f);
            let mut seen = p.seen();
            let lies = |id, at: Vec3, said| orbiters_character::wear::Seen {
                id,
                what: orbiters_character::wear::What::Tracker,
                system: 1,
                pose: Some(orbiters_character::wear::Pose::new(at + Vec3::new(1e-4, 0.0, 0.0) * (t * 40.0).sin(), any_way(3)).flipped()),
                said,
            };
            seen.push(lies(40, beside, None));
            seen.push(lies(41, Vec3::new(0.0, 1.0, 0.15), Some(Role::Other)));
            w.step(&orbiters_character::wear::Input { seen: &seen, hands: p.hands, dt: DT });
            t += DT;
        }
        let c = w.calibration();
        println!("desk {beside}: {:?}", c.trackers.iter().map(|t| (t.id, t.role)).collect::<Vec<_>>());
        for t in &c.trackers {
            let on = p.worn.iter().find(|x| x.id == t.id).map(|x| x.on);
            assert_eq!(t.role, on, "{beside} {}", t.id);
        }
    }
}

/// In first person nothing of the head is left but one point inside it; in the mirror it is whole. Both from one pose.
#[test]
fn the_head_is_there_in_the_mirror_only() {
    let mut p = dressed(1.75, 0, (0.0, Vec3::ZERO));
    let mut w = wearer(Build::DIGITIGRADE, How { height: Some(1.75), ..How::default() });
    let f = story(&p, 0.0);
    p.step(&mut w, &f, DT);
    let c = orbiters_character::made_up::character(Build::DIGITIGRADE);
    let s = w.skeleton();
    let head = s.find("Head").unwrap();
    let (mut own, mut mirror) = (vec![], vec![]);
    w.palette(false, &mut own);
    w.palette(true, &mut mirror);
    let (rig, rest) = orbiters_character::rig::Rig::new(&c).unwrap();
    let binds = orbiters_character::mesh::Model::new(&c, &rest, &rig.faces, rig.floor).unwrap().binds;
    let mut on_head = 0;
    for ((b, _), (own, mirror)) in binds.iter().zip(own.iter().zip(&mirror)) {
        if s.under(*b, head) {
            on_head += 1;
            assert_eq!(own.transform_point3(Vec3::new(0.3, 1.5, 0.2)), s.world_pos(head));
            assert!(mirror.determinant().abs() > 1e-6);
        } else {
            assert_eq!(own, mirror);
        }
    }
    assert!(on_head > 6 && on_head < binds.len(), "ears and eyes go with it: {on_head}");
}

/// How far the part of each foot that stands moved: its heel or its toes, whichever less, metres.
fn slid(before: &[Vec3; 4], now: &[Vec3; 4], ground: [f32; 2]) -> f32 {
    let mut slid = f32::INFINITY;
    for k in 0..2 {
        for j in 0..2 {
            if now[k * 2 + j].y < ground[j] + 0.006 && before[k * 2 + j].y < ground[j] + 0.006 {
                slid = slid.min(before[k * 2 + j].distance(now[k * 2 + j]));
            }
        }
    }
    slid
}

/// With head and hands alone, however they walk and turn: one foot always stands, and what stands does not slide.
#[test]
fn a_foot_that_stands_does_not_slide() {
    let ways: [(&str, fn(f32) -> (Vec3, f32)); 5] = [
        ("walk", |t| (Vec3::Z * 1.2 * t, 0.0)),
        ("slowly", |t| (Vec3::Z * 0.35 * t, 0.0)),
        ("back", |t| (Vec3::Z * -0.7 * t, 0.0)),
        ("aside", |t| (Vec3::X * 0.7 * t, 0.0)),
        ("turn", |t| (Vec3::ZERO, 150.0 * t)),
    ];
    for (name, way) in ways {
        let mut p = dressed(1.75, 0, (0.0, Vec3::ZERO));
        let p_rig = p.rig.clone();
        let mut w = wearer(Build::HUMAN, How { height: Some(1.75), ..How::default() });
        let (heel, high) = (p.rig.body.heel * p.rig.unit * p.size, w.skeleton().world_pos(w.skeleton().find("Left ankle").unwrap()).y * p.size);
        let feet = |w: &Wearer| {
            let at = |n: &str| w.skeleton().world_pos(w.skeleton().find(n).unwrap());
            let sole = |n: &str, part| at(n) + p_rig.part(w.skeleton(), part).1 * Vec3::new(0.0, -high, -heel);
            [sole("Left ankle", Part::FootL), at("Left toe"), sole("Right ankle", Part::FootR), at("Right toe")]
        };
        let mut before: Option<[Vec3; 4]> = None;
        let mut ground = [0.0; 2];
        let (mut most, mut frames, mut behind) = (0.0f32, 0, 0.0f32);
        for i in 0..288 {
            let t = i as f32 * DT;
            let (at, yaw) = way((t - 1.0).max(0.0));
            let mut f = p.frame();
            f.root = Root::at(at / (p.rig.unit * p.size), yaw);
            f.feet = p.ctx.stand(&f.root);
            f.pose = orbiters_character::anim::stand::relaxed();
            p.step(&mut w, &f, DT);
            let now = feet(&w);
            if i == 40 {
                ground = [now[0].y, now[1].y];
            }
            if let Some(b) = before.filter(|_| i > 41) {
                let s = slid(&b, &now, ground);
                if s.is_finite() {
                    most = most.max(s);
                } else {
                    frames += 1;
                }
                let hips = w.skeleton().world_pos(w.skeleton().find("Hips").unwrap());
                let mid = (now[0] + now[2]) * 0.5 - hips;
                behind = behind.max(Vec3::new(mid.x, 0.0, mid.z).length());
            }
            before = Some(now);
        }
        assert!(most < 0.006 && frames < 28 && behind < 0.32, "{name}: slides {most} m, {frames} frames in the air, {behind} m behind");
        println!("{name}: slides {:.1} mm a frame, no foot down in {frames} of 246, feet {:.0} cm from under the hips", most * 1e3, behind * 1e2);
    }
}

/// From 17 to 144 pictures a second.
#[test]
fn at_any_frame_rate() {
    for (rate, n) in [(17.0, 3), (38.0, 3), (144.0, 3), (17.0, 0), (144.0, 0)] {
        let mut p = dressed(1.75, n, (0.0, Vec3::ZERO));
        let mut w = wearer(Build::HUMAN, How { height: Some(1.75), ..How::default() });
        let t = tell_at(&mut p, &mut w, 2.0, 1.0 / rate, |_, _, _| {});
        let name = format!("{} points at {rate} a second", 3 + n);
        if n == 0 {
            guessed(&t, &name);
        } else {
            within(&name, &t, &ALL, SIX);
            assert!(t.jump < 0.5, "{name}: {}", t.jump);
        }
    }
}

/// Nobody said how tall they are: standing tells.
#[test]
fn a_height_nobody_told() {
    for (height, n) in [(1.5, 0), (1.95, 0), (1.5, 3), (1.95, 3)] {
        let mut p = dressed(height, n, (0.0, Vec3::ZERO));
        let mut w = wearer(Build::HUMAN, How::default());
        let t = tell(&mut p, &mut w, 3.0, |_, _, _| {});
        let name = format!("{} points, {height}, never told", 3 + n);
        if n == 0 {
            guessed(&t, &name);
        } else {
            within(&name, &t, &ALL, SIX);
        }
    }
}

/// An avatar built otherwise than the person: its eyes are theirs, its hands where theirs are if its arms are long enough, and its
/// feet stand on the ground.
#[test]
fn avatars_of_another_build() {
    for (name, build) in [("small", Build::SMALL), ("digitigrade", Build::DIGITIGRADE)] {
        for measure in [Measure::Height, Measure::Arms] {
            for lock in [Lock::Head, Lock::Both] {
                for n in [0, 3, 8] {
                    let mut p = dressed(1.75, n, (0.0, Vec3::ZERO));
                    let mut w = wearer(build, How { height: Some(1.75), measure, lock });
                    let rest = w.skeleton().clone();
                    let (mut eyes, mut hands, mut under, mut over, mut hips) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
                    let mut t = 0.0;
                    while t < END {
                        let f = story(&p, t);
                        p.step(&mut w, &f, DT);
                        t += DT;
                        if t < 2.0 {
                            continue;
                        }
                        let s = w.skeleton();
                        let size = s.local_scale[0].x / rest.local_scale[0].x;
                        let at = |n: &str| s.world_pos(s.find(n).unwrap());
                        let mine = (at("Eye_L") + at("Eye_R")) * 0.5;
                        eyes = eyes.max(mine.distance(p.eyes()) / size);
                        if t < 11.5 {
                            for (k, h) in ["Left wrist", "Right wrist"].into_iter().enumerate() {
                                let reach = ["Left arm", "Right arm"][k];
                                let long = (at(["Left elbow", "Right elbow"][k]) - at(reach)).length() + (at(h) - at(["Left elbow", "Right elbow"][k])).length();
                                if p.bone(h).distance(at(reach)) < long * 0.97 {
                                    hands = hands.max(p.bone(h).distance(at(h)));
                                }
                            }
                            let low = at("Left ankle").y.min(at("Right ankle").y) - rest.world_pos(rest.find("Left ankle").unwrap()).y * size;
                            (under, over) = (under.min(low), over.max(low));
                            hips = hips.max(at("Hips").distance(p.bone("Hips")));
                        }
                    }
                    // As far as its own proportions let it: the eyes always (to where the made-up ones have their view point), hands
                    // that are in reach, and with trackers one foot always on the ground.
                    let name = format!("{name} {measure:?} {lock:?} {n}");
                    assert!(eyes < 0.02, "{name}: eyes {eyes}");
                    assert!(hands < 0.03, "{name}: hands {hands}");
                    assert!(under > -0.005 && (n == 0 || over < 0.035 || measure == Measure::Arms), "{name}: feet {under} to {over}");
                    println!("{name} {measure:?} {lock:?} {:>2} points: eyes {:.1} cm (of its own size), hands {:.1}, lower ankle {:.1} to {:.1}, hips {:.1}", 3 + n, eyes * 1e2, hands * 1e2, under * 1e2, over * 1e2, hips * 1e2);
                }
            }
        }
    }
}

/// Trackers and a headset, the controllers put away: the arms hang.
#[test]
fn hands_put_away() {
    let mut p = dressed(1.75, 3, (0.0, Vec3::ZERO));
    let mut w = wearer(Build::HUMAN, How { height: Some(1.75), ..How::default() });
    p.hands_lost = [true; 2];
    let t = tell(&mut p, &mut w, 2.0, |_, _, _| {});
    // (Theirs are not hanging: only the wrist's own place differs.)
    within("no hands", &t, &ALL, Off { hips: 2.5, elbows: 30.0, hands: 60.0, ..SIX });
}

