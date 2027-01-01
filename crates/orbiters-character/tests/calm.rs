//! A chain of PhysBones that whips about by itself is calmed and stays calm; a lively one is left alone.
use glam::{Quat, Vec3};
use orbiters_character::acts::{ACTS, Act};
use orbiters_character::made_up::{Build, character};
use orbiters_character::mesh::Model;
use orbiters_character::physbone::PhysBoneChain;
use orbiters_character::physdata::{ColliderSettings, PhysBoneSettings};
use orbiters_character::player::Player;
use orbiters_character::rig::Rig;
use orbiters_character::skeleton::Skeleton;
use orbiters_character::touch::Spot;
use std::sync::Arc;

/// Hips with a tail of `n` bones out behind them.
fn tail(n: usize, long: f32) -> Skeleton {
    let mut at = vec![Vec3::ZERO, Vec3::Y];
    at.extend((0..=n).map(|i| if i == 0 { Vec3::NEG_Z * 0.1 } else { Vec3::NEG_Z * long / n as f32 }));
    let len = at.len();
    Skeleton::new((0..len).map(|i| format!("b{i}")).collect(), (0..len as i32).map(|i| i - 1).collect(), at, vec![Quat::IDENTITY; len], vec![Vec3::ONE; len])
}
fn settings() -> PhysBoneSettings {
    PhysBoneSettings { enabled: true, root: 2, version: 1, integration_type: 1, is_animated: true, allow_grabbing: 1, grab_movement: 1.0, ..Default::default() }
}

struct Moves {
    /// Degrees its middle and its tip turn about its root in a twentieth of a second, on the whole, from second `after` on.
    middle: f32,
    tip: f32,
    calmed: usize,
}
/// Bends as a tail does by itself; its hips go to and fro by `shake` (metres, times a second). All of it stands still after `still`.
fn play(c: &mut PhysBoneChain, sk: &mut Skeleton, fps: f32, secs: f32, after: f32, still: f32, shake: (f32, f32)) -> Moves {
    let n = sk.len() - 3;
    let (mut was, mut sum, mut seen) = (None, [0.0; 2], 0.0);
    for i in 0..(secs * fps) as usize {
        let t = i as f32 / fps;
        let s = t.min(still);
        sk.reset_pose();
        let go = shake.0 * (s * shake.1 * std::f32::consts::TAU).sin();
        sk.local_pos[1].x = 0.012 * (s * 1.6).sin() + go;
        sk.local_rot[1] = Quat::from_rotation_y((6.0 * (s * 1.4).sin() + 250.0 * go).to_radians());
        for b in 0..n {
            let along = b as f32 / n as f32;
            let (up, right) = (if along < 0.45 { -90.0 } else { 90.0 } / n as f32, 60.0 / n as f32 * (s * 1.4 - 4.0 * along).sin());
            sk.local_rot[2 + b] = Quat::from_rotation_y(-right.to_radians()) * Quat::from_rotation_x(up.to_radians());
        }
        sk.update_world();
        // (As it hangs there at first, like the player's.)
        if i == 0 {
            c.reset(sk);
        }
        c.step(sk, 1.0 / fps);
        assert!(sk.world.iter().all(|m| m.is_finite()));
        let from = sk.world_pos(2);
        let is = [2 + n / 2, 2 + n].map(|b| (sk.world_pos(b) - from).normalize());
        if i % (fps / 20.0).max(1.0) as usize == 0 {
            if let Some(was) = was.replace(is).filter(|_| t > after) {
                (0..2).for_each(|k| sum[k] += is[k].angle_between(was[k]).to_degrees());
                seen += 1.0;
            }
        }
    }
    Moves { middle: sum[0] / seen, tip: sum[1] / seen, calmed: c.calmed() }
}

/// What is calm enough, degrees in a twentieth of a second. Looked at from the tenth second on: for some seconds the slowest of the wild
/// ones look just like a lively healthy one, and that one must be left alone. So they are only known, and calmed, after that.
const MIDDLE: f32 = 7.0;
const TIP: f32 = 10.0;

#[test]
fn a_chain_that_feeds_itself_is_calmed_and_stays_calm() {
    let (mut wild, mut bad) = (0, vec![]);
    for n in [18, 26, 34] {
        for spring in [0.9, 1.0] {
            for pull in [0.02, 0.1, 0.3] {
                for (version, limit) in [(0, 0.0), (1, 20.0), (1, 45.0)] {
                    let cfg = PhysBoneSettings { version, spring, pull, limit_type: i32::from(limit > 0.0), max_angle_x: limit, ..settings() };
                    let mut sk = tail(n, 1.2);
                    let mut c = PhysBoneChain::new(cfg, Arc::new([]), &sk);
                    let who = format!("{n} bones, momentum {spring}, pull {pull}, {version} {limit}");
                    let m = play(&mut c, &mut sk, 60.0, 14.0, 10.0, 99.0, (0.0, 0.0));
                    if m.middle > MIDDLE || m.tip > TIP {
                        bad.push(format!("{who}: {:.1} and {:.1} degrees, calmed {}", m.middle, m.tip, m.calmed));
                    }
                    if m.calmed == 0 {
                        continue;
                    }
                    wild += 1;
                    // It does not begin again, at another rate either, and it is still where nothing moves it.
                    let again = play(&mut c, &mut sk, 20.0, 3.0, 0.0, 9.0, (0.0, 0.0));
                    if again.middle > MIDDLE || again.tip > TIP {
                        bad.push(format!("{who}, again: {:.1} and {:.1} degrees", again.middle, again.tip));
                    }
                    let still = play(&mut c, &mut sk, 60.0, 4.0, 3.0, 0.5, (0.0, 0.0));
                    if still.tip > 3.0 {
                        bad.push(format!("{who}, still: {:.1} degrees", still.tip));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} of 54:\n{}", bad.len(), bad.join("\n"));
    assert!(wild > 20, "only {wild} of these were wild: this looks at nothing");
}

/// Its end has no momentum of its own and is pulled home hard: what goes wild is before it.
#[test]
fn one_that_is_wild_in_the_middle_is_calmed_too() {
    use orbiters_character::physdata::{Curve, Key};
    let curve = |from: f32, to: f32| {
        let key = |time: f32, value: f32| Key { time, value, in_slope: 0.0, out_slope: 0.0, weighted_mode: 0, in_weight: 0.0, out_weight: 0.0 };
        Curve { keys: vec![key(0.0, from), key(0.55, from), key(0.75, to), key(1.0, to)] }
    };
    let (mut wild, mut bad) = (0, vec![]);
    for n in [26, 34, 40] {
        for pull in [0.05, 0.1, 0.3] {
            let cfg = PhysBoneSettings { spring: 1.0, spring_curve: curve(1.0, 0.0), pull, pull_curve: curve(0.3, 1.0), ..settings() };
            let mut sk = tail(n, 1.2);
            let mut c = PhysBoneChain::new(cfg, Arc::new([]), &sk);
            let m = play(&mut c, &mut sk, 60.0, 14.0, 10.0, 99.0, (0.0, 0.0));
            wild += usize::from(m.calmed > 0);
            if m.middle > MIDDLE || m.tip > TIP {
                bad.push(format!("{n} bones, pull {pull}: {:.1} and {:.1} degrees, calmed {}", m.middle, m.tip, m.calmed));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert!(wild > 2, "only {wild} of these were wild");
}

#[test]
fn a_collider_does_not_throw_it_about_for_ever() {
    let (mut met, mut bad) = (0, vec![]);
    for i in 0..240 {
        let r = |k: u32, a: f32, b: f32| a + (b - a) * ((i as f32 * 12.9898 + k as f32 * 78.233).sin() * 43758.547).rem_euclid(1.0);
        let balls: Vec<_> = (0..3)
            .map(|k| ColliderSettings { enabled: true, radius: r(k * 4, 0.05, 0.35), position: Vec3::new(r(k * 4 + 1, -0.1, 0.1), r(k * 4 + 2, 0.6, 1.1), r(k * 4 + 3, -0.6, 0.0)), rotation: Quat::IDENTITY, root: 0, ..Default::default() })
            .collect();
        let cfg = PhysBoneSettings { version: i % 2, integration_type: i / 2 % 2, spring: 0.9, pull: r(20, 0.05, 0.9), radius: 0.05, colliders: vec![0, 1, 2], limit_type: i / 4 % 2, max_angle_x: 60.0, ..settings() };
        let mut sk = tail(12, 1.2);
        let mut c = PhysBoneChain::new(cfg, balls.into(), &sk);
        let m = play(&mut c, &mut sk, 60.0, 14.0, 10.0, 1.0, (0.0, 0.0));
        met += usize::from(m.calmed > 0);
        if m.middle > MIDDLE || m.tip > TIP {
            bad.push(format!("{i}: {:.1} and {:.1} degrees, calmed {}", m.middle, m.tip, m.calmed));
        }
    }
    assert!(bad.is_empty(), "{} of 240:\n{}", bad.len(), bad.join("\n"));
    assert!(met > 2, "none of these was thrown about");
}

#[test]
fn a_lively_one_is_left_alone_however_many_bones_it_has() {
    let (mut most, mut bad) = (0.0f32, vec![]);
    for n in [2, 3, 7, 12, 20, 29, 40] {
        for spring in [0.0, 0.3, 0.6] {
            for (pull, stiffness) in [(0.1, 0.2), (0.2, 0.0), (0.4, 0.0), (0.5, 0.2)] {
                for (integration_type, long) in [(0, 0.5), (1, 0.5), (0, 1.2), (1, 1.2)] {
                    for shake in [(0.0, 0.0), (0.2, 1.0), (0.1, 2.0), (0.05, 3.0)] {
                        for fps in [72.0, 20.0] {
                            let cfg = PhysBoneSettings { integration_type, spring, pull, stiffness, ..settings() };
                            let mut sk = tail(n, long);
                            let mut c = PhysBoneChain::new(cfg, Arc::new([]), &sk);
                            let m = play(&mut c, &mut sk, fps, 5.0, 1.0, 9.0, shake);
                            most = most.max(m.tip);
                            if m.calmed > 0 {
                                bad.push(format!("{n} bones, momentum {spring}, pull {pull}, {integration_type}, {long} m, {shake:?} at {fps}: {:.1} degrees", m.tip));
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
    assert!(most > 10.0, "none of these moved much: {most}");
}

/// Every animation, and a hand that pulls the tail about in it.
#[test]
fn no_animation_and_no_hand_calms_it() {
    let c = character(Build::DIGITIGRADE);
    let (rig, skel) = Rig::new(&c).unwrap();
    let binds = Model::new(&c, &skel, &rig.faces, rig.floor).unwrap().binds;
    let rig = Arc::new(rig);
    std::thread::scope(|s| {
        for act in ACTS {
            for fps in [60.0, 20.0] {
                let mut p = Player::new(&c, rig.clone(), skel.clone(), binds.clone(), act);
                s.spawn(move || {
                    p.play(act);
                    let quiet = act.intro_len + act.idle_len;
                    for i in 0..((quiet + 6.0) * fps) as usize {
                        let t = i as f32 / fps - quiet;
                        if t >= 0.0 {
                            let hold = p.aim(Spot::Tail);
                            match (t * fps).round() as usize {
                                0 => p.press(hold),
                                _ if t < 3.0 => p.drag(hold.at + Vec3::new((t * 14.0).sin(), (t * 9.0).cos(), 0.2) * 0.3 * p.rig.unit),
                                _ if p.touch.shown().pulls => p.let_go(),
                                _ => {}
                            }
                        }
                        p.advance(1.0 / fps);
                        for c in p.chains() {
                            assert_eq!(c.calmed(), 0, "{} at {:.1} s, {fps} a second: {}", act.id, i as f32 / fps, c.settings.object);
                        }
                    }
                });
            }
        }
    });
}

/// Wild settings on a whole avatar, whatever it plays: calm after some seconds, and from the beginning in the next animation.
#[test]
fn a_wild_tail_is_calm_in_every_animation() {
    let mut c = character(Build::DIGITIGRADE);
    // As many bones as such tails have.
    let k = &c.skeleton;
    let (mut names, mut parents, mut pos, mut rot, mut scale) = (k.names.clone(), k.parents.clone(), k.rest_pos.clone(), k.rest_rot.clone(), k.rest_scale.clone());
    let mut last = k.find("Tail7").unwrap();
    for i in 8..30 {
        names.push(format!("Tail{i}"));
        parents.push(last as i32);
        pos.push(k.rest_pos[k.find("Tail7").unwrap()] * 0.35);
        rot.push(Quat::IDENTITY);
        scale.push(Vec3::ONE);
        last = names.len() - 1;
    }
    c.skeleton = Skeleton::new(names, parents, pos, rot, scale);
    let tail = c.phys_bones.iter_mut().find(|p| p.object == "Tail").unwrap();
    *tail = PhysBoneSettings { object: "Tail".into(), root: tail.root, spring: 1.0, pull: 0.05, ..settings() };
    // The same one with settings as most have them: how much the animations move it.
    let mut tame = c.clone();
    let tail = tame.phys_bones.iter_mut().find(|p| p.object == "Tail").unwrap();
    (tail.spring, tail.pull) = (0.2, 0.2);
    let (rig, skel) = Rig::new(&c).unwrap();
    let binds = Model::new(&c, &skel, &rig.faces, rig.floor).unwrap().binds;
    let rig = Arc::new(rig);
    let bad: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = ACTS.iter().map(|act| {
            let mut p = Player::new(&c, rig.clone(), skel.clone(), binds.clone(), act);
            let mut tame = Player::new(&tame, rig.clone(), skel.clone(), binds.clone(), act);
            s.spawn(move || {
                let bones = p.rig.tails[0].clone();
                // Degrees its tip turns in a twentieth of a second, on the whole, from second `after` to `to`.
                let turns = |p: &mut Player, act: &'static Act, after: usize, to: usize| {
                    p.play(act);
                    let (mut was, mut sum, mut seen) = (None, 0.0, 0.0);
                    for i in 0..to * 60 {
                        p.advance(1.0 / 60.0);
                        let at = |k: usize| p.skel.world_pos(bones[k]);
                        let is = (at(bones.len() - 1) - at(bones.len() - 3)).normalize();
                        if i % 3 == 0
                            && let Some(was) = was.replace(is).filter(|_| i > after * 60)
                        {
                            sum += is.angle_between(was).to_degrees();
                            seen += 1.0;
                        }
                    }
                    (sum / seen, p.chains().iter().map(|c| c.calmed()).max().unwrap_or(0))
                };
                let (tip, times) = turns(&mut p, act, 5, 20);
                let (next, _) = turns(&mut p, &ACTS[0], 0, 5);
                let [own, own_next] = [turns(&mut tame, act, 5, 20).0, turns(&mut tame, &ACTS[0], 0, 5).0];
                println!("{}: {tip:.1} degrees where the animation has {own:.1}, next {next:.1} where it has {own_next:.1}", act.id);
                (tip > own + 8.0 || next > own_next + 8.0 || times == 0).then(|| format!("{}: {tip:.1} degrees, calmed {times}, in the next one {next:.1}", act.id))
            })
        }).collect();
        all.into_iter().filter_map(|h| h.join().unwrap()).collect()
    });
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
