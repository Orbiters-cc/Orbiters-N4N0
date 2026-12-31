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
        within(&name, &t, &FIRST, feet(Off { feet: 5.5, knees: 7.5, ..NOT_YET }));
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
                key: 0,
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

/// One step aside, slow or quick, and a turn on the spot, by the stick or by themselves: the feet are under the body again as soon as anybody's would be.
#[test]
fn no_foot_is_left_behind() {
    let glide = |t: f32, long: f32| ramp(t, 0.0, long, 1e3, 1e3 + 1.0);
    let ways: [(&str, f32, Vec3, f32); 8] = [
        ("30 cm aside", 0.6, Vec3::X * 0.30, 0.0),
        ("50 cm aside", 0.7, Vec3::X * 0.50, 0.0),
        ("50 cm aside, slowly", 1.5, Vec3::X * 0.50, 0.0),
        ("50 cm back", 0.7, Vec3::Z * -0.50, 0.0),
        ("a snap of 45 degrees", 0.001, Vec3::ZERO, 45.0),
        ("a snap of 90 degrees", 0.001, Vec3::ZERO, 90.0),
        ("half round", 1.2, Vec3::ZERO, 180.0),
        ("half round, slowly", 3.0, Vec3::ZERO, -180.0),
    ];
    let mut bad = vec![];
    for (name, long, to, turn) in ways {
        let mut p = dressed(1.75, 0, (0.0, Vec3::ZERO));
        let mut w = wearer(Build::HUMAN, How { height: Some(1.75), ..How::default() });
        let (mut most, mut late) = (0.0f32, 0.0f32);
        for i in 0..(5.0 / DT) as usize {
            let t = i as f32 * DT - 1.0;
            let k = glide(t, long);
            let mut f = p.frame();
            f.root = Root::at(to * k / (p.rig.unit * p.size), turn * k);
            f.feet = p.ctx.stand(&f.root);
            f.pose = orbiters_character::anim::stand::relaxed();
            p.step(&mut w, &f, DT);
            if t < 0.0 {
                continue;
            }
            // The middle of the feet from under the hips.
            let at = |n: &str| w.skeleton().world_pos(w.skeleton().find(n).unwrap());
            let mid = (at("Left ankle") + at("Right ankle")) * 0.5 - at("Hips");
            let far = Vec3::new(mid.x, 0.0, mid.z).length();
            most = most.max(far);
            if far > 0.10 {
                late = (t - long).max(0.0);
            }
        }
        let said = format!("{name}: feet {:.0} cm from under the hips at most, within 10 cm {late:.2} s after", most * 1e2);
        println!("{said}");
        if most > 0.32 || late > 0.8 {
            bad.push(said);
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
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


/// Somebody told by three trackers alone, as SteamVR gives them, not by a body: they look down at themselves, lift a foot, step out,
/// put their hips aside, and one foot's tracker is lost and found. Hips and ankles go as far as their trackers do.
#[test]
fn hips_and_feet_go_where_their_trackers_go() {
    use orbiters_character::wear::{HandInput, Input, Pose, Seen, What};
    let v = Vec3::new;
    // Neck, waist, left foot, right foot, OpenVR's axes. Whoever steps out or puts the hips aside sinks a little: legs and backs are only so long.
    let stand = [v(0.0, 1.508, 0.13), v(0.0, 0.95, -0.10), v(-0.12, 0.10, -0.02), v(0.12, 0.10, -0.02)];
    let moved = |by: [Vec3; 4]| [0, 1, 2, 3].map(|i| stand[i] + by[i]);
    let up = moved([Vec3::ZERO, Vec3::ZERO, v(0.0, 0.28, -0.36), Vec3::ZERO]);
    let out = moved([v(0.05, -0.05, 0.0), v(0.10, -0.05, 0.0), Vec3::ZERO, v(0.30, 0.0, -0.03)]);
    let aside = moved([v(0.05, -0.06, 0.0), v(0.16, -0.05, 0.02), Vec3::ZERO, Vec3::ZERO]);
    let mut wrong = vec![];
    for (sway, other) in [(0.0, false), (0.003, false), (0.0, true), (0.003, true)] {
        let mut w = wearer(Build::HUMAN, How::default());
        let mut t = 0.0f32;
        // Goes on by so many seconds: where hips, ankles and knees are then, and the farthest an ankle went in one frame.
        let mut run = |w: &mut Wearer, from: [Vec3; 4], to: [Vec3; 4], pitch: f32, secs: f32, walk: f32, lost: bool| {
            let (begun, mut jump) = (t, 0.0f32);
            while t < begun + secs {
                let k = ramp(t - begun, 0.0, 0.6, 1e3, 1e3 + 1.0);
                let a = std::f32::consts::TAU * t / 2.6;
                let turn = Quat::from_rotation_y(35f32.to_radians() * walk * (a / 2.0).sin());
                let sways = v(sway * (1.9 * t).sin(), 0.0, sway * (1.3 * t).cos());
                let at = |i: usize| {
                    let lift = if i > 1 { 0.16 * walk * (a + (i - 2) as f32 * std::f32::consts::PI).sin().max(0.0) } else { 0.0 };
                    v(0.10 * walk * a.sin(), lift, 0.0) + turn * from[i].lerp(to[i], k) + if i < 2 { sways } else { Vec3::ZERO }
                };
                // They nod about the neck; the eyes go down and ahead with it.
                let look = turn * Quat::from_rotation_x(pitch.to_radians());
                let mut seen = vec![Seen { id: 0, key: 0, what: What::Head, system: 1, pose: Some(Pose::new(at(0) + look * v(0.0, 0.093, -0.134), look)), said: None }];
                for (i, x) in [-0.35, 0.35].into_iter().enumerate() {
                    seen.push(Seen { id: 1 + i as u32, key: 0, what: [What::HandL, What::HandR][i], system: 1, pose: Some(Pose::new(turn * v(x, 1.1, -0.35), turn)), said: None });
                }
                let space = if other { Pose::new(v(1.5, 0.06, -2.0), Quat::from_rotation_y(70f32.to_radians())) } else { Pose::HERE };
                for (i, role) in [(1, Role::Waist), (2, Role::FootL), (3, Role::FootR)] {
                    let pose = (!(lost && i == 2)).then(|| space.inverse().of(Pose::new(at(i), turn)));
                    seen.push(Seen { id: 2 + i as u32, key: 0, what: What::Tracker, system: if other { 2 } else { 1 }, pose, said: (!other).then_some(role) });
                }
                let ankle = |w: &Wearer| w.skeleton().world_pos(w.skeleton().find("Left ankle").unwrap());
                let before = ankle(w);
                w.step(&Input { seen: &seen, hands: [HandInput::default(); 2], dt: DT });
                if t > begun {
                    jump = jump.max(ankle(w).distance(before) * 100.0);
                }
                t += DT;
            }
            (["Hips", "Left ankle", "Right ankle", "Left knee", "Right knee"].map(|n| w.skeleton().world_pos(w.skeleton().find(n).unwrap()) * 100.0), jump)
        };
        run(&mut w, stand, stand, -5.0, 4.5, 0.0, false);
        if other {
            run(&mut w, stand, stand, -10.0, 14.0, 1.0, false);
        }
        let zero = run(&mut w, stand, stand, -50.0, 2.5, 0.0, false).0;
        let name = format!("sways {sway}, another space {other}");
        println!("{name}: stands {zero:.1?}");
        let mut from = stand;
        for (what, to, lost, secs) in
            [("left foot up", up, false, 2.5), ("steps out", out, false, 2.5), ("hips aside", aside, false, 2.5), ("foot up again", up, false, 2.5), ("its tracker lost", up, true, 3.0), ("and found", up, false, 1.0)]
        {
            let (now, jump) = run(&mut w, from, to, -50.0, secs, 0.0, lost);
            let off = [0, 1, 2].map(|i| {
                let by = (to[i + 1] - stand[i + 1]) * 100.0;
                (now[i] - zero[i]).distance(v(by.x, by.y, -by.z))
            });
            println!("  {what}: hips {:.1} cm off, left ankle {:.1}, right ankle {:.1}; an ankle went {jump:.1} cm in a frame at most", off[0], off[1], off[2]);
            // Never more than 2.5 cm, of a jump no more than a quick foot's in a frame, and knees bend ahead.
            let most = 2.5;
            let ahead = (0..2).all(|i| now[3 + i].z > now[0].z.min(now[1 + i].z) - 1.0);
            if off[0] > most || (!lost && off[1] > most) || off[2] > most || jump > 5.0 || !ahead {
                wrong.push(format!("{name}, {what}: {off:.1?}, {jump:.1} cm in a frame, {now:.1?}"));
            }
            from = to;
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The pelvis rests, as somebody's who sits or leans on something, while the back bends and the head goes with it: the waist's
/// tracker is still on them, whether SteamVR says so or not. Taken off and left behind it is on nobody.
#[test]
fn a_waist_that_rests_is_still_worn() {
    for (said, bend, sway) in [(false, 12.0, 0.003), (true, 12.0, 0.003), (false, 28.0, 0.001), (true, 28.0, 0.001), (true, 28.0, 0.0)] {
        let mut p = dressed(1.75, 3, (0.0, Vec3::ZERO));
        if said {
            p.worn.iter_mut().for_each(|w| w.said = Some(w.on));
        }
        let mut w = wearer(Build::HUMAN, How { height: Some(1.75), ..How::default() });
        let name = format!("said {said}, bends {bend}, sways {sway}");
        let (mut t, mut hips, mut gone) = (0.0f32, 0.0f32, 0);
        while t < 14.0 {
            let mut f = p.frame();
            let s = if t < 2.0 { 0.009 } else { sway } / (p.rig.unit * p.size);
            f.root.pos += Vec3::new((1.7 * t).sin(), 0.0, (1.1 * t + 0.7).sin()) * s;
            let k = ramp(t, 4.0, 5.0, 7.0, 8.0) + ramp(t, 9.0, 11.0, 1e3, 1e3 + 1.0);
            f.pose = orbiters_character::anim::stand::relaxed().torso(j(bend * k, 0.0, 0.0));
            p.step(&mut w, &f, DT);
            if t > 2.0 {
                hips = hips.max(off(&p, &w).hips);
                gone += i32::from(!w.calibration().trackers.iter().any(|t| t.id == 10 && t.role == Some(Role::Waist)));
            }
            t += DT;
        }
        println!("{name}: hips at most {hips:.1} cm off, {gone} frames without the waist");
        assert!(gone == 0 && hips < 3.0, "{name}: {hips:.1} cm, {gone}");
        // Put down there, while they walk away.
        let there = p.seen()[3];
        for i in 0..400 {
            let mut f = p.frame();
            f.root.pos += Vec3::new(0.0, 0.0, 0.004 * i as f32) / (p.rig.unit * p.size);
            p.pose(&f);
            let mut seen = p.seen();
            seen[3] = there;
            w.step(&orbiters_character::wear::Input { seen: &seen, hands: p.hands, dt: DT });
        }
        assert!(w.calibration().trackers.iter().all(|t| t.id != 10 || t.role.is_none()), "{name}: left behind and still worn");
    }
}

/// Trackers of another system than the headset's, nobody having walked yet: the feet are under the body, not a step beside it, from
/// the first moment on; and nobody sees them go to where they are measured to be.
#[test]
fn feet_are_under_the_body_before_the_systems_are_lined_up() {
    // Somebody stands and sways a little, a foot up as it begins or not, their feet as people have them; shifts from one foot to the
    // other; then walks a few steps and turns.
    fn person(p: &Person, t: f32, apart: [Vec3; 2], begins: f32) -> Frame {
        let u = p.rig.unit * p.size;
        let mut f = p.frame();
        let walked = 1.2 * ramp(t, 9.0, 12.0, 14.0, 17.0);
        f.root = Root::at(Vec3::new(0.0, 0.0, walked) / u, 100.0 * ramp(t, 11.0, 13.0, 15.0, 17.0));
        f.feet = p.ctx.stand(&f.root);
        f.root.pos += Vec3::new(0.011 * (1.9 * t).sin(), 0.0, 0.012 * (1.3 * t + 0.4).cos()) / u;
        let steps = (std::f32::consts::TAU * 0.9 * t).sin() * (ramp(t, 5.0, 5.5, 8.0, 8.5) + ramp(t, 9.0, 9.5, 16.5, 17.0));
        for (i, foot) in f.feet.iter_mut().enumerate() {
            let up = (if i == 0 { steps } else { -steps }).max(0.0);
            foot.pos += Quat::from_rotation_y(f.root.yaw.to_radians()) * apart[i] + Vec3::Y * 0.07 * up;
        }
        f.feet[0].pos += Vec3::new(0.0, 0.28, 0.25) * begins * ramp(t, -1.0, -0.5, 0.6, 1.0);
        f.pose = orbiters_character::anim::stand::relaxed();
        f
    }
    let beside = [Vec3::ZERO; 2];
    let wide = [Vec3::new(-0.10, 0.0, 0.0), Vec3::new(0.08, 0.0, 0.0)];
    let before = [Vec3::new(-0.02, 0.0, 0.09), Vec3::new(0.02, 0.0, -0.07)];
    let ahead = [Vec3::new(0.0, 0.0, 0.05); 2];
    for (name, build) in [("human", Build::HUMAN), ("digitigrade", Build::DIGITIGRADE)] {
        for (stands, apart, begins, height, turned, shift) in [
            ("beside each other", beside, 0.0, 1.75, 1.2, Vec3::new(1.5, 0.06, -2.0)),
            ("a foot up at first", beside, 1.0, 1.6, 1.2, Vec3::new(1.5, 0.06, -2.0)),
            ("wide", wide, 0.0, 1.9, -2.4, Vec3::new(-0.4, -1.0, 0.9)),
            ("one before the other", before, 0.0, 1.55, 3.0, Vec3::new(3.0, 0.9, 1.0)),
            ("ahead", ahead, 0.0, 1.75, 0.5, Vec3::new(0.2, 0.0, 0.3)),
        ] {
            let mut p = dressed(height, 3, (turned, shift));
            let mut w = wearer(build, How { height: Some(height), ..How::default() });
            let mut alone = wearer(build, How { height: Some(height), ..How::default() });
            // Standing, going from foot to foot, walking and turning, after; and the farthest a foot went in a frame beyond their own.
            let (mut worst, mut jump) = ([0.0f32; 4], 0.0f32);
            let mut was: Option<[(Vec3, Vec3); 2]> = None;
            let mut t = 0.0;
            while t < 20.0 {
                let f = person(&p, t, apart, begins);
                p.step(&mut w, &f, DT);
                let seen = p.seen();
                alone.step(&orbiters_character::wear::Input { seen: &seen[..3], hands: p.hands, dt: DT });
                let at = |w: &Wearer, n: &str| w.skeleton().world_pos(w.skeleton().find(n).unwrap());
                let now = ["Left ankle", "Right ankle"].map(|n| (p.bone(n), at(&w, n)));
                let part = if t < 5.0 { 0 } else if t < 9.0 { 1 } else if t < 17.0 { 2 } else { 3 };
                if t > 1.0 {
                    for (n, (real, drawn)) in ["Left ankle", "Right ankle"].into_iter().zip(now) {
                        // From where theirs is; at first, from how the avatar stands of itself, or on its way from there.
                        let ground = |v: Vec3| v.with_y(0.0) * 100.0;
                        let (to, off) = (ground(at(&alone, n) - real), ground(drawn - real));
                        let on = if part == 0 { (off.dot(to) / to.length_squared().max(1e-6)).clamp(0.0, 1.0) } else { 0.0 };
                        worst[part] = worst[part].max((off - to * on).length());
                    }
                    if let Some(was) = was {
                        for (a, b) in now.iter().zip(was) {
                            jump = jump.max(((a.1 - b.1).length() - (a.0 - b.0).length()) * 100.0);
                        }
                    }
                }
                was = Some(now);
                t += DT;
            }
            println!("{name}, {stands}: feet off by {:.1} cm standing, {:.1} going from foot to foot, {:.1} walking and turning, {:.1} after; {jump:.1} cm a frame", worst[0], worst[1], worst[2], worst[3]);
            assert!(worst[0] < 4.0 && worst[1] < 7.5 && worst[2] < 10.0 && worst[3] < 3.0 && jump < 4.2, "{name}, {stands}: {worst:?} {jump}");
        }
    }
}
