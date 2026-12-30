//! A pointer that goes about as people's do, for the animation that chases it: nothing jumps, no foot slides, whatever it does.
use glam::{Vec2, Vec3};
use orbiters_character::acts::{Act, act};
use orbiters_character::format::Character;
use orbiters_character::made_up::{Build, character};
use orbiters_character::mesh::Model;
use orbiters_character::player::Player;
use orbiters_character::rig::{PARTS, Part, Rig};
use std::sync::Arc;

/// Made-up, the same each time.
struct Any(u32);
impl Any {
    fn to(&mut self, a: f32, b: f32) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        a + (b - a) * ((self.0 >> 8) as f32 / 16_777_216.0)
    }
}

fn runs(name: &str, c: &Character) {
    let (rig, skel) = Rig::new(c).unwrap();
    let model = Model::new(c, &skel, &rig.faces, rig.floor).unwrap();
    let act = act("red-dot").unwrap();
    let first = Player::new(c, Arc::new(rig), skel, model.binds, act);
    let found: Vec<String> = std::thread::scope(|s| {
        let work: Vec<_> = (0..8u32).map(|k| (k, first.again())).map(|(k, p)| s.spawn(move || (k * 4..k * 4 + 4).flat_map(|n| one(p.again(), act, n)).collect::<Vec<_>>())).collect();
        work.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    assert!(found.is_empty(), "{name}: {}\n{}", found.len(), found.join("\n"));
}

fn one(mut p: Player, act: &'static Act, n: u32) -> Vec<String> {
    const DT: f32 = 1.0 / 60.0;
    let mut any = Any(n * 7919 + 13);
    let u = p.rig.unit;
    p.play(act);
    let (mut at, mut to, mut speed, mut round) = (Vec2::new(0.4, 1.2), Vec2::new(0.4, 1.2), 1.0, 0.0f32);
    // What it does now, and for how long: 0 lies still, 1 goes to a place, 2 goes round, 3 is away.
    let (mut does, mut left) = (3, any.to(1.0, 9.0));
    let (mut last, mut before): (Vec<Vec3>, Vec<f32>) = (vec![], vec![]);
    let mut held: [Option<Vec3>; 4] = [None; 4];
    let mut found: Vec<(&str, f32, String)> = vec![];
    for i in 0..60 * 60 {
        left -= DT;
        if left < 0.0 {
            does = (any.to(0.0, 10.0) as i32).min(9);
            does = if does < 3 { 0 } else if does < 7 { 1 } else if does < 8 { 2 } else { 3 };
            left = [any.to(0.5, 7.0), any.to(0.2, 1.5), any.to(1.0, 4.0), any.to(0.1, 5.0)][does as usize];
            to = Vec2::new(any.to(-0.95, 0.95), any.to(-0.15, 2.1));
            speed = any.to(0.3, 6.0);
        }
        match does {
            1 => at += (to - at).clamp_length_max(speed * DT),
            2 => {
                round += DT * 9.0;
                at += Vec2::from_angle(round) * 0.35 * 9.0 * DT;
            }
            _ => {}
        }
        p.ctx.around.dot = (does != 3).then(|| at.extend(0.0));
        p.advance(DT);
        let t = i as f32 * DT;
        let mut say = |what: &'static str, v: f32, on: Part| match found.iter_mut().find(|f| f.0 == what) {
            Some(f) if f.1 >= v => {}
            Some(f) => (f.1, f.2) = (v, format!("{t:.2} s {:?} {:.2} low {:.2} dot {at:.2} {on:?}", p.ctx.chase.game, p.ctx.chase.t, p.ctx.chase.low)),
            None => found.push((what, v, format!("{t:.2} s {:?} {:.2} low {:.2} dot {at:.2} {on:?}", p.ctx.chase.game, p.ctx.chase.t, p.ctx.chase.low))),
        };
        let now: Vec<Vec3> = PARTS.iter().map(|&q| p.rig.part(&p.skel, q).0 / u).collect();
        if now.iter().any(|v| !v.is_finite()) {
            say("not a number", 1.0, Part::Hips);
            break;
        }
        let own = PARTS.iter().position(|q| *q == Part::TailBase).unwrap_or(PARTS.len());
        if !last.is_empty() {
            let step: Vec<f32> = now.iter().zip(&last).map(|(a, b)| a.distance(*b)).collect();
            if t > 0.3 {
                for (q, (d, b)) in step.iter().zip(&before).take(own).enumerate() {
                    if *d > 0.11 && *d > b * 4.0 + 0.03 {
                        say("jumps", *d, PARTS[q]);
                    }
                    if *d > 0.21 {
                        say("too fast", *d, PARTS[q]);
                    }
                }
            }
            before = step;
        }
        last = now;
        for k in 0..2 {
            let foot = p.frame.feet[k];
            for (j, q) in p.rig.sole(&p.skel, k).map(|q| q / u).iter().enumerate() {
                let q0 = &mut held[k * 2 + j];
                if q.y < -0.012 {
                    say("foot below the ground", -q.y, Part::FootL);
                }
                if foot.hold > 0.95 && q.y < 0.006 {
                    let from = q0.get_or_insert(*q);
                    let d = Vec2::new(q.x - from.x, q.z - from.z).length();
                    if d > 0.025 {
                        say("slides", d, Part::FootL);
                    }
                } else {
                    *q0 = None;
                }
            }
        }
        let b = p.rig.bends(&p.skel);
        for (k, b) in b.iter().enumerate() {
            if *b > if k < 2 { 152.0 } else { 158.0 } {
                say(if k < 2 { "elbow" } else { "knee" }, *b, Part::Hips);
            }
        }
    }
    found.into_iter().map(|(w, v, s)| format!("{n}: {w} {v:.3} at {s}")).collect()
}

#[test]
fn a_human_chases_it() {
    runs("human", &character(Build::HUMAN));
}
#[test]
fn a_small_one_chases_it() {
    runs("small", &character(Build::SMALL));
}
#[test]
fn one_with_paws_chases_it() {
    runs("digitigrade", &character(Build::DIGITIGRADE));
}
/// `CHARACTERS=<file>;<file>`: those too.
#[test]
fn those_given_chase_it() {
    for f in std::env::var("CHARACTERS").unwrap_or_default().split(';').filter(|f| !f.is_empty()) {
        runs(f, &Character::read(&std::fs::read(f).unwrap()[..]).unwrap());
    }
}
