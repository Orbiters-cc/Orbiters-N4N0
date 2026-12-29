//! A hand on it: whatever it does and wherever it is taken, no foot slides, nothing jumps, and it goes back to what it did.
use glam::Vec3;
use orbiters_character::acts::ACTS;
use orbiters_character::check::{Hands, touched};
use orbiters_character::made_up::{Build, character};
use orbiters_character::mesh::Model;
use orbiters_character::player::Player;
use orbiters_character::rig::Rig;
use orbiters_character::touch::Spot;
use std::sync::Arc;

fn player(b: Build) -> Player {
    let c = character(b);
    let (rig, skel) = Rig::new(&c).unwrap();
    let model = Model::new(&c, &skel, &rig.faces, rig.floor).unwrap();
    Player::new(&c, Arc::new(rig), skel, model.binds, &ACTS[0])
}

/// The most a joint's speed changes in one frame of 1/60 s, hip heights a second, and how far a foot may slide.
const JOLT: f32 = 0.75;
const SLIDE: f32 = 0.02;

fn all(name: &str, build: Build) {
    let v = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
    let hands = [
        Hands::Click(Spot::Head),
        Hands::Click(Spot::ShoulderR),
        Hands::Click(Spot::Chest),
        Hands::Click(Spot::Back),
        Hands::Clicks(Spot::HandL, 4),
        Hands::Pull(Spot::HandR, v(0.75, 0.1, 0.5), 1.4),
        Hands::Pull(Spot::HandL, v(-0.9, 0.2, 0.2), 0.0),
        Hands::Pull(Spot::Head, v(0.3, -0.15, 0.1), 0.8),
        Hands::Pull(Spot::Tail, v(-0.9, 0.1, -0.3), 1.0),
    ];
    let found: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = ACTS
            .iter()
            .enumerate()
            .map(|(n, act)| {
                s.spawn(move || {
                    let mut p = player(build);
                    let mut q = p.again();
                    let mut found = vec![];
                    for (k, h) in hands.into_iter().enumerate() {
                        // Any moment of it, the same one every time.
                        let x = ((n * 31 + k * 17 + 7) as f32 * 0.618_034).fract();
                        let at = (act.intro_len + act.idle_len) * x;
                        p.touch.seed((n * 100 + k) as u32);
                        let f = touched(&mut p, &mut q, act, at, h);
                        let mut wrong = f.wrong.clone();
                        if f.slides.0 > SLIDE {
                            wrong.push(format!("a foot slides {:.3} at {:.2}", f.slides.0, f.slides.1));
                        }
                        if f.jolt.0 > JOLT {
                            wrong.push(format!("{:?} jolts by {:.2} at {:.2}", f.jolt.2, f.jolt.0, f.jolt.1));
                        }
                        println!("{} from {at:.2} {h:?}: jolt {:.2} {:?} at {:.2}, far {:.2}, back {:.1}, {:?}", act.id, f.jolt.0, f.jolt.2, f.jolt.1, f.far, f.back, f.reactions);
                        found.extend(wrong.into_iter().map(|w| format!("{name}, {} from {at:.2}, {h:?} {:?}: {w}", act.id, f.reactions)));
                    }
                    found
                })
            })
            .collect();
        all.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    assert!(found.is_empty(), "{} found\n{}", found.len(), found.join("\n"));
}

#[test]
fn a_human_takes_it() {
    all("human", Build::HUMAN);
}
#[test]
fn one_with_paws_and_a_tail_takes_it() {
    all("digitigrade", Build::DIGITIGRADE);
}
#[test]
fn a_small_one_with_a_big_head_takes_it() {
    all("small", Build::SMALL);
}
#[test]
fn long_arms_and_no_fingers_take_it() {
    all("long arms", Build { arms: 1.35, scale: 1.7, chest: false, fingers: false, ..Build::HUMAN });
}
