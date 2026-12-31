//! All animations on bodies of every build: no made-up avatar's foot slides, no joint breaks, no loop jumps.
use orbiters_character::acts::ACTS;
use orbiters_character::check::look;
use glam::Quat;
use orbiters_character::format::{Character, HumanBone, Mesh};
use orbiters_character::made_up::{Build, character};
use orbiters_character::measure::Missing;
use orbiters_character::mesh::Model;
use orbiters_character::player::Player;
use orbiters_character::rig::Rig;
use std::sync::Arc;

fn player(c: &Character) -> Result<Player, Missing> {
    let (rig, skel) = Rig::new(c)?;
    let model = Model::new(c, &skel, &rig.faces, rig.floor)?;
    Ok(Player::new(c, Arc::new(rig), skel, model.binds, &ACTS[0]))
}

#[test]
fn every_animation_holds_on_every_build() {
    let builds = [
        ("human", Build::HUMAN),
        ("small, with a big head", Build::SMALL),
        ("digitigrade", Build::DIGITIGRADE),
        ("long arms", Build { arms: 1.35, ..Build::HUMAN }),
        ("broad, arms hanging", Build { girth: 1.4, shoulders: 1.2, arms_down: 0.9, ..Build::HUMAN }),
        ("scaled, without chest or fingers", Build { scale: 1.7, chest: false, fingers: false, ..Build::HUMAN }),
        ("a tiny root, known by names only", Build { scale: 0.01, unmapped: true, ..Build::DIGITIGRADE }),
    ];
    let found: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = builds
            .iter()
            .map(|(name, b)| {
                s.spawn(move || {
                    let mut p = player(&character(*b)).unwrap();
                    ACTS.iter()
                        .flat_map(|a| {
                            // (Arms a third longer than anyone's have the elbow of a hand on its hip a little beside the lane.)
                            let akimbo = b.arms > 1.2 && a.id == "bit-crooked";
                            look(&mut p, a).into_iter().filter(move |f| !(akimbo && f.what.starts_with("beside") && f.worst < 0.08)).map(move |f| format!("{name}, {}: {} {:.3} at {:.2} s, {} times", a.id, f.what, f.worst, f.at, f.times))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        all.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// An avatar made with its legs apart stands as one made with them together, and its animations hold. What that spread is does not
/// push its arms away either.
#[test]
fn an_avatar_made_with_its_legs_apart_stands_with_its_feet_under_it() {
    use orbiters_character::format::HumanBone as H;
    for b in [Build::HUMAN, Build::DIGITIGRADE, Build { girth: 1.4, ..Build::HUMAN }] {
        let together = player(&character(b)).unwrap();
        let mut c = character(b);
        let ankle = |c: &Character, h: H| c.skeleton.world_pos(c.bone(h).unwrap()).x.abs();
        let before = ankle(&c, H::FootL);
        for (leg, foot, way) in [(H::UpperLegL, H::FootL, -1.0f32), (H::UpperLegR, H::FootR, 1.0)] {
            // The whole leg out, the sole still flat.
            for (bone, turn) in [(leg, way * 0.45), (foot, -way * 0.45)] {
                let i = c.bone(bone).unwrap();
                let world = glam::Quat::from_rotation_z(turn) * c.skeleton.world_rot[i];
                c.skeleton.set_world_rot(i, world);
                c.skeleton.rest_rot[i] = c.skeleton.local_rot[i];
            }
        }
        assert!(ankle(&c, H::FootL) > before + 0.2, "the legs are apart in the mesh");
        let mut p = player(&c).unwrap();
        let (is, was) = (p.rig.body.stand_half, together.rig.body.stand_half);
        assert!((is - was).abs() < 0.035, "stands {is} wide, not {was}");
        let hand = |p: &mut Player| {
            p.play(orbiters_character::acts::act("stroll-in").unwrap());
            p.seek(10.0);
            [H::HandL, H::HandR].map(|h| p.skel.world_pos(c.bone(h).unwrap()).x.abs() / p.rig.unit)
        };
        let mut other = together;
        for (a, b) in hand(&mut p).into_iter().zip(hand(&mut other)) {
            assert!((a - b).abs() < 0.04, "a hand {a} from the middle, not {b}");
        }
        let found: Vec<String> =
            ACTS.iter().flat_map(|a| look(&mut p, a).into_iter().map(move |f| format!("{}: {} {:.3} at {:.2} s", a.id, f.what, f.worst, f.at))).collect();
        assert!(found.is_empty(), "{}", found.join("\n"));
    }
}

/// Heads turn as people's do, eyes first, in every animation: what is quicker is a blow, a dog's shake or a broken picture. And no
/// arm is wrung at the shoulder.
#[test]
fn heads_turn_like_a_persons_and_no_arm_is_wrung() {
    for b in [Build::HUMAN, Build::DIGITIGRADE] {
        let mut p = player(&character(b)).unwrap();
        for a in ACTS {
            let m = orbiters_character::check::motion(&mut p, a);
            let (speed, push) = match a.id {
                "eyes-on-phone" | "rainy-day" | "glitch-warp" => (1300.0, 37000.0),
                _ => (570.0, 12000.0),
            };
            assert!(m.head.speed < speed && m.head.push < push, "{}: {:?}", a.id, m.head);
            assert!(m.twist.0 < if a.id == "five-more-minutes" { 140.0 } else { 80.0 }, "{}: {:?}", a.id, m.twist);
        }
    }
}

/// How everything moves, printed: `ORBITERS_CHARACTER_FILES` measures characters of this computer.
#[test]
fn how_it_moves() {
    let mut all: Vec<(String, Character)> = vec![("human".into(), character(Build::HUMAN)), ("digitigrade".into(), character(Build::DIGITIGRADE))];
    for f in std::env::var("ORBITERS_CHARACTER_FILES").iter().flat_map(|f| f.split(';')) {
        all.push((f[f.len().saturating_sub(15)..].into(), Character::read(&std::fs::read(f).unwrap()).unwrap()));
    }
    for (name, c) in &all {
        let mut p = player(c).unwrap();
        for a in ACTS {
            let m = orbiters_character::check::motion(&mut p, a);
            let of = |x: orbiters_character::check::Most| format!("{:5.0}/s {:6.0}/s2 at {:5.2}", x.speed, x.push, x.at);
            println!(
                "{name:>12} {:>18}: head {} | chest {} | arms {} | hands {:4.1}/s {:5.0}/s2 at {:5.2} | twist {:4.0} at {:.1} | high {:4.0} at {:.1} | beside {:.2} at {:.1} | inside {:.3} at {:.1}",
                a.id,
                of(m.head),
                of(m.chest),
                of(m.upper_arms),
                m.hands.speed,
                m.hands.push,
                m.hands.at,
                m.twist.0,
                m.twist.1,
                m.high.0,
                m.high.1,
                m.beside.0,
                m.beside.1,
                m.inside.0,
                m.inside.1
            );
        }
    }
}

#[test]
fn measures_do_not_depend_on_scale_axes_or_names() {
    let body = |b| Rig::new(&character(b)).unwrap().0.body;
    let a = body(Build::DIGITIGRADE);
    for b in [
        Build { scale: 40.0, ..Build::DIGITIGRADE },
        Build { turned: false, ..Build::DIGITIGRADE },
        Build { unmapped: true, ..Build::DIGITIGRADE },
        Build { tall: 0.1, ..Build::DIGITIGRADE },
    ] {
        let b = body(b);
        for (x, y) in [(a.height, b.height), (a.arm, b.arm), (a.toe, b.toe), (a.tail, b.tail), (a.head_side, b.head_side), (a.shoulders_up, b.shoulders_up)] {
            assert!((x - y).abs() < 2e-3, "{a:?}\n{b:?}");
        }
        assert!(b.has_tail);
    }
}

#[test]
fn soles_above_or_below_the_avatars_origin_stand_on_the_ground() {
    let mut c = character(Build::HUMAN);
    // The whole body 20 cm up in the avatar's own space.
    c.skeleton.rest_pos[1].y += 0.2;
    c.skeleton.reset_pose();
    c.skeleton.update_world();
    let mut p = player(&c).unwrap();
    assert!((p.rig.unit - 0.94).abs() < 0.01 && (p.rig.floor - 0.2).abs() < 0.01, "{} {}", p.rig.unit, p.rig.floor);
    p.advance(0.0);
    p.seek(ACTS[0].intro_len + 1.0);
    assert!(p.rig.sole(&p.skel, 0)[0].y.abs() < 0.03);
    // Five metres up, and of its legs nothing is drawn (a robe, a ghost): the ground is under what there is of it.
    let mut c = character(Build::HUMAN);
    let legs = [HumanBone::UpperLegL, HumanBone::UpperLegR].map(|b| c.bone(b).unwrap());
    for m in &mut c.meshes {
        for (joints, weights) in m.joints.iter().zip(&mut m.weights) {
            (0..4).filter(|k| legs.iter().any(|l| c.skeleton.under(m.skin_bones[joints[*k] as usize], *l))).for_each(|k| weights[k] = 0.0);
        }
    }
    c.skeleton.rest_pos[1].y += 5.0;
    let (rig, _) = Rig::new(&c).unwrap();
    assert!((4.9..5.3).contains(&rig.floor), "{}", rig.floor);
}

/// 60526: saved in its project lying down, on its head or with a leg up, it stands here as it was built, of the same measures.
#[test]
fn an_avatar_saved_in_another_pose_stands_as_it_was_built() {
    for build in [Build::HUMAN, Build::DIGITIGRADE] {
        let c = character(build);
        let body = |c: &Character| Rig::new(c).map(|(r, _)| (r.unit, r.body));
        let (unit, built) = body(&c).unwrap();
        for (bone, turn) in [(HumanBone::Hips, -1.57), (HumanBone::Hips, 3.1), (HumanBone::UpperLegL, -1.9)] {
            let mut c = c.clone();
            let i = c.bone(bone).unwrap();
            let over = c.skeleton.world_rot[c.skeleton.parent(i).unwrap()];
            c.skeleton.rest_rot[i] = over.inverse() * Quat::from_rotation_x(turn) * over * c.skeleton.rest_rot[i];
            let (u, is) = body(&c).unwrap_or_else(|e| panic!("{bone:?} {turn}: {e:?}"));
            for (is, was) in [(u, unit), (is.height, built.height), (is.toe, built.toe), (is.hip_half, built.hip_half), (is.head_front, built.head_front), (is.tail, built.tail)] {
                assert!((is - was).abs() < 0.02, "{bone:?} {turn}: {is} for {was}");
            }
            // (With nothing that says how it was built it is refused, and how it lies is said.)
            c.meshes.iter_mut().for_each(|m| m.bind_poses.iter_mut().for_each(|b| *b = glam::Mat4::ZERO));
            assert!(body(&c).is_err());
        }
    }
}

#[test]
fn a_strange_avatar_is_refused_in_words() {
    let why = |f: &dyn Fn(&mut Character)| {
        let mut c = character(Build::HUMAN);
        f(&mut c);
        player(&c).err()
    };
    let rename = |c: &mut Character, part: &str| {
        c.humanoid.clear();
        c.skeleton.names.iter_mut().filter(|n| n.contains(part)).for_each(|n| *n = "bone".into());
    };
    assert_eq!(why(&|c| rename(c, "Hips")), Some(Missing::Hips));
    assert_eq!(why(&|c| rename(c, "Head")), Some(Missing::Head));
    assert_eq!(why(&|c| rename(c, "wrist")), Some(Missing::Arms));
    assert_eq!(why(&|c| rename(c, "knee")), Some(Missing::Legs));
    assert_eq!(why(&|c| c.meshes.clear()), Some(Missing::Mesh));
    assert_eq!(why(&|c| c.meshes = vec![Mesh::default()]), Some(Missing::Mesh));
    assert!(matches!(why(&|c| c.skeleton.rest_scale.iter_mut().for_each(|s| *s *= 0.0)), Some(Missing::NotStanding(_))));
    assert!(matches!(why(&|c| c.skeleton.rest_pos[3].y = -3.0), Some(Missing::NotStanding(_))));
    assert!(matches!(why(&|c| c.skeleton.rest_pos[5].x = f32::NAN), Some(Missing::NotStanding(_))));
}

#[test]
fn tail_and_ears_are_found_by_name_or_by_their_physbones() {
    let c = character(Build::DIGITIGRADE);
    let tail = |c: &Character| Rig::new(c).unwrap().0.tails.first().map_or(0, Vec::len);
    assert_eq!(tail(&c), 7);
    let mut other = c.clone();
    other.skeleton.names.iter_mut().filter(|n| n.starts_with("Tail")).enumerate().for_each(|(i, n)| *n = format!("Bone.{i}"));
    assert_eq!(tail(&other), 7);
    other.phys_bones.clear();
    assert_eq!(tail(&other), 0);
}

#[test]
fn an_hour_of_standing_there_keeps_its_clock_small() {
    let mut p = player(&character(Build::SMALL)).unwrap();
    p.play(&ACTS[5]);
    for _ in 0..400 {
        p.advance(0.2);
    }
    assert!(p.time < 40.0);
}

/// Told where to go from moment to moment, on every build: it gets there and stands as asked, no foot moves while it stands on the
/// ground, and neither the body nor the feet jump, whatever the goal does.
#[test]
fn a_live_walk_arrives_and_its_feet_hold() {
    use orbiters_character::anim::{Goal, Walker};
    use orbiters_character::ctx::Ctx;
    use orbiters_character::frame::Root;
    use orbiters_character::glam::{Vec3, vec3};
    for b in [Build::HUMAN, Build::SMALL, Build::DIGITIGRADE] {
        let p = player(&character(b)).unwrap();
        let ctx = &Ctx::new(p.rig.clone(), Arc::new(p.skel.clone()));
        let mut w = Walker::new(ctx, Root::default());
        let dt = 1.0 / 60.0;
        let mut was = w.go(ctx, dt, &Goal::stand(&Root::default()));
        for i in 0..1500 {
            let t = i as f32 * dt;
            // There, back halfway, aside, round, a push from the side, and home.
            let goal = match t {
                t if t < 1.3 => Goal::to(vec3(0.0, 0.0, 3.0)),
                t if t < 6.0 => Goal::to(vec3(1.4, 0.0, 0.5)).speed(2.6).facing(0.0),
                t if t < 9.0 => Goal::to(vec3(0.7, 0.0, 0.5)).keeping(0.0),
                t if t < 14.0 => Goal::to(vec3(0.7, 0.0, 0.5)).facing(170.0),
                _ => Goal::to(Vec3::ZERO).facing(-20.0),
            };
            if i == 780 {
                w.knock(vec3(0.8, 0.0, 0.3));
            }
            let now = w.go(ctx, dt, &goal);
            assert!((now.root.pos - was.root.pos).length() < 3.2 * dt, "the body jumps at {t:.2}");
            for k in 0..2 {
                let (a, b) = (was.feet[k], now.feet[k]);
                let far = (b.pos - a.pos).length();
                assert!(far < 9.0 * dt, "foot {k} jumps by {far:.3} at {t:.2}");
                if a.pos.y < 1e-4 && b.pos.y < 1e-4 {
                    assert!(far < 0.004, "foot {k} slides by {far:.4} at {t:.2}");
                }
            }
            was = now;
        }
        assert!(w.stands_still() && w.root().pos.length() < 0.06 && (w.root().yaw + 20.0).abs() < 4.0, "{:?}", w.root());
    }
}

/// Stolen up on nobody: the first walks came down flat on bent legs, sank to each foot and rocked over it.
#[test]
fn a_walk_lands_on_the_heel_of_a_straight_leg_and_stays_level() {
    use orbiters_character::acts::{Act, Brings, Still};
    use orbiters_character::anim::{Gait, along, stand, walk};
    use orbiters_character::ctx::Ctx;
    use orbiters_character::frame::{Frame, Root};
    use orbiters_character::glam::vec3;
    use orbiters_character::rig::Part;
    const STEPS: u32 = 8;
    const LONG: f32 = 0.66;
    fn goes(t: f32, ctx: &Ctx) -> Frame {
        let g = Gait { vary: 0.0, ..Gait::WALK };
        let path = |t: f32| Root::at(vec3(0.0, 0.0, LONG * (STEPS as f32 - 0.8) * along(t, 0.0, STEPS, &g)), 0.0);
        let w = walk(ctx, t, 0.0, STEPS, true, &g, ctx.feet(&path(99.0), 1.0, 8.0), path);
        Frame { root: w.root, feet: w.feet, pose: stand::relaxed() + w.pose, ..Frame::new(ctx) }
    }
    static WALKS: Act = Act {
        id: "walks",
        intro_len: 6.0,
        idle_len: 4.0,
        echo: 0.0,
        crossfade: 0.1,
        brings: Brings::Nothing,
        still: Still { at: 1.0, x: 0.0, low: 0.0, high: 2.0 },
        intro: goes,
        idle: |_, ctx| Frame::new(ctx),
    };
    for (name, build) in [("human", Build::HUMAN), ("small", Build::SMALL), ("digitigrade", Build::DIGITIGRADE)] {
        let mut p = player(&character(build)).unwrap();
        p.play(&WALKS);
        p.advance(0.0);
        let (mut high, mut low, mut aside, mut landings) = (f32::MIN, f32::MAX, 0.0f32, 0);
        let mut was = [1.0f32; 2];
        // The middle of it: no first and no last steps.
        while p.time < 6.0 * Gait::WALK.step {
            p.advance(1.0 / 60.0);
            let feet = p.frame.feet;
            if p.time > 2.0 * Gait::WALK.step {
                let hips = p.rig.part(&p.skel, Part::Hips).0 / p.rig.unit;
                (high, low, aside) = (high.max(hips.y), low.min(hips.y), aside.max(hips.x.abs()));
                for k in 0..2 {
                    if was[k] > 1e-4 && feet[k].pos.y <= 1e-4 {
                        landings += 1;
                        let knee = p.rig.bends(&p.skel)[2 + k];
                        assert!(feet[k].roll < -13.0, "{name}: the toes are up at a landing, not {:.0}", feet[k].roll);
                        assert!(name == "digitigrade" || knee < 27.0, "{name}: a leg lands straight, not bent by {knee:.0}");
                    }
                }
            }
            was = feet.map(|f| f.pos.y);
        }
        assert!(landings >= 3, "{name}: {landings} landings");
        assert!(high - low < 0.055 && aside < 0.02, "{name}: level, not {:.3} up and down and {aside:.3} aside", high - low);
    }
}
