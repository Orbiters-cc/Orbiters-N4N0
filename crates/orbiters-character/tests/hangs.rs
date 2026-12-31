//! What a hand holds, and what floats by one, goes where somebody pulls that hand: the flame over a palm, the cup, the phone, the rod.
use glam::{Quat, Vec3};
use orbiters_character::acts::ACTS;
use orbiters_character::frame::Frame;
use orbiters_character::fx::{Anchor, Fx};
use orbiters_character::made_up::{Build, character};
use orbiters_character::mesh::Model;
use orbiters_character::player::Player;
use orbiters_character::rig::{Part, Rig};
use orbiters_character::touch::{Spot, own::How};
use std::sync::Arc;

/// How far a thing in a hand may leave the place it has there, and how far one that floats may once the hand has stood still a
/// moment; on the way it trails by as much as its spring lets it. Hip heights.
const HELD: f32 = 0.085;
/// All but a few moments, where a hand is just coming to it or leaving it.
const MOSTLY: f32 = 0.04;
const FLOATS: f32 = 0.08;
const TRAILS: f32 = 0.45;

fn player(b: Build) -> Player {
    let c = character(b);
    let (rig, skel) = Rig::new(&c).unwrap();
    let model = Model::new(&c, &skel, &rig.faces, rig.floor).unwrap();
    Player::new(&c, Arc::new(rig), skel, model.binds, &ACTS[0])
}

/// The things that are loose or on the chest: a name, and the box in stage space.
fn things(p: &Player, f: &Frame) -> Vec<(String, bool, Vec3, Quat, Vec3)> {
    let u = p.rig.unit;
    let stood = |on: Option<Part>, a: Vec3, q: Quat| {
        on.map_or((a, q), |on| {
            let (o, r) = p.rig.part(&p.skel, on);
            (o / u + r * a, r * q)
        })
    };
    let chest = |on: Option<Part>| matches!(on, None | Some(Part::Chest | Part::UpperChest));
    let mut all = vec![];
    for (k, m) in f.meshes.iter().enumerate() {
        let [a, b] = m.mesh.bounds();
        let (at, q) = stood(m.on, m.pos + m.turn * ((a + b) * 0.5 * m.size), m.turn);
        all.push((format!("mesh {k} of {:?}", m.on), chest(m.on) && m.opacity > 0.3, at, q, ((b - a) * 0.5 * m.size).abs()));
    }
    for (k, m) in f.props.iter().enumerate() {
        let t = m.turn;
        let q = Quat::from_rotation_y(t.x.to_radians()) * Quat::from_rotation_x(t.y.to_radians()) * Quat::from_rotation_z(-t.z.to_radians());
        let (at, q) = stood(m.on, m.pos, q);
        all.push((format!("prop {k} of {:?}", m.on), chest(m.on) && m.opacity > 0.3, at, q, m.size.abs() * 0.5));
    }
    all
}
fn lights(f: &Frame) -> Vec<(String, Vec3)> {
    let mut all = vec![];
    for (k, x) in f.fx.iter().enumerate() {
        match x {
            Fx::Sprite(s) => {
                if let Anchor::At(a) = s.at {
                    all.push((format!("sprite {k}"), a));
                }
            }
            Fx::Emit(e) => {
                if let Anchor::At(a) = e.at {
                    all.push((format!("emitter {k}"), a));
                }
            }
            _ => {}
        }
    }
    if f.light.lamp_color.max_element() > 1e-3 {
        all.push(("lamp".into(), f.light.lamp));
    }
    all
}

fn all(build: Build) {
    const DT: f32 = 1.0 / 60.0;
    let v = Vec3::new;
    let pulls = [(Spot::HandR, v(0.5, 0.35, 0.3)), (Spot::HandL, v(-0.5, 0.2, 0.4)), (Spot::HandR, v(-0.3, 0.5, 0.2)), (Spot::Chest, v(0.4, 0.0, 0.5))];
    let found: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = ACTS
            .iter()
            .map(|act| {
                s.spawn(move || {
                    let mut p = player(build);
                    let mut q = p.again();
                    let u = p.rig.unit;
                    let mut found = vec![];
                    let (mut worst, mut seen) = ([0.0f32; 3], [0usize; 2]);
                    let mut off = vec![];
                    for n in 0..8 {
                        let (spot, by) = pulls[n % 4];
                        let at = act.intro_len * 0.7 + (act.intro_len * 0.3 + act.idle_len) * (n as f32 + 0.5) / 8.0;
                        for q in [&mut p, &mut q] {
                            q.play(act);
                            q.time = at;
                            q.advance(0.0);
                        }
                        let h = p.aim(spot);
                        p.press(h);
                        for i in 0..100 {
                            let t = i as f32 * DT;
                            p.drag(h.at + by * u * orbiters_character::anim::smooth(t / 0.6));
                            p.advance(DT);
                            q.advance(DT);
                            let part = |p: &Player, x: Part| {
                                let (a, r) = p.rig.part(&p.skel, x);
                                (a / u, r)
                            };
                            let mut say = |k: usize, d: f32, most: f32, what: &str| {
                                worst[k] = worst[k].max(d);
                                let new = !found.iter().any(|x: &String| x.contains(what) && x.contains(&format!("from {at:.2}")));
                                if d > most && new && found.len() < 12 {
                                    found.push(format!("{} from {at:.2}, {spot:?} pulled, after {t:.2}: {what} is {d:.3} off", act.id));
                                }
                            };
                            for (a, b) in things(&p, &p.frame).iter().zip(&things(&q, &q.frame)) {
                                if !b.1 || b.4.to_array().iter().filter(|x| **x > 0.26).count() > 1 {
                                    continue;
                                }
                                let away = |t: &(String, bool, Vec3, Quat, Vec3), p: Vec3| ((t.3.inverse() * (p - t.2)).abs() - t.4).max(Vec3::ZERO).length();
                                // (One that only touches things has none in it: a card on the wall stays there.)
                                let empty = |hand: Part| q.frame.touched.hangs.iter().any(|h| h.by == hand && h.how == How::Own && h.within == 0.0);
                                // (What one sits on stays under one, its stirrups at the feet, whatever becomes of the hand on it.)
                                let seat = q.frame.touched.hangs.iter().any(|h| h.how == How::Seat);
                                let by = if seat { [Part::FootL, Part::FootR] } else { [Part::HandL, Part::HandR] };
                                for hand in by.into_iter().filter(|h| !empty(*h)) {
                                    let (was, is) = (away(b, part(&q, hand).0), away(a, part(&p, hand).0));
                                    if was < 0.02 && (seat || b.2.y > 0.93) {
                                        seen[0] += 1;
                                        off.push(is - was);
                                        say(0, is - was, HELD, &format!("{} {:.2} in {hand:?}", a.0, a.4));
                                    }
                                }
                            }
                            for h in q.frame.touched.hangs.iter().filter(|h| h.how == How::Floats) {
                                for (a, b) in lights(&p.frame).iter().zip(&lights(&q.frame)) {
                                    let (now, was) = (part(&p, h.by).0, part(&q, h.by).0);
                                    let nearer = q.frame.touched.hangs.iter().any(|o| o.by != h.by && b.1.distance(part(&q, o.by).0) / o.within < b.1.distance(was) / h.within);
                                    if !nearer && b.1.distance(was) < h.within * 0.45 {
                                        seen[1] += 1;
                                        let d = (a.1 - now).distance(b.1 - was);
                                        say(1, d, TRAILS, &a.0);
                                        if t > 1.35 {
                                            say(2, d, FLOATS, &format!("{} at rest", a.0));
                                        }
                                    }
                                }
                            }
                        }
                        p.let_go();
                    }
                    off.sort_by(f32::total_cmp);
                    let most = off.get(off.len() * 97 / 100).copied().unwrap_or(0.0);
                    if most > MOSTLY {
                        found.push(format!("{}: {most:.3} off in more than 3 of 100 moments", act.id));
                    }
                    println!("{}: held {most:.3}, {:.3} of {}, floating {:.3}, at rest {:.3} of {}", act.id, worst[0], seen[0], worst[1], worst[2], seen[1]);
                    found
                })
            })
            .collect();
        all.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    assert!(found.is_empty(), "{} found\n{}", found.len(), found.join("\n"));
}

#[test]
fn a_human_keeps_hold() {
    all(Build::HUMAN);
}
#[test]
fn one_with_paws_keeps_hold() {
    all(Build::DIGITIGRADE);
}
