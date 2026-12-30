//! No hand is turned over on its forearm, bent farther than a wrist bends, or somewhere else from one frame to the next.
//! `CHARACTERS=<file>;<file>` looks at those too, `ONLY=<id>` at one animation.
use orbiters_character::acts::{ACTS, Act};
use orbiters_character::format::Character;
use orbiters_character::made_up::{Build, character};
use orbiters_character::mesh::Model;
use orbiters_character::player::Player;
use orbiters_character::rig::Rig;
use std::sync::Arc;

/// Past the limits by more than this, degrees, and turned by more than this from one frame of 1/60 s to the next.
const OVER: f32 = 4.0;
const TURNS: f32 = 26.0;

fn player(c: &Character) -> Player {
    let (rig, skel) = Rig::new(c).unwrap();
    let model = Model::new(c, &skel, &rig.faces, rig.floor).unwrap();
    Player::new(c, Arc::new(rig), skel, model.binds, &ACTS[0])
}

/// The worst of an animation from its beginning to its idle's second time round, and how much of the time a hand is past its limits.
fn worst(p: &mut Player, act: &'static Act) -> Vec<String> {
    p.play(act);
    p.advance(0.0);
    let mut found = vec![];
    let mut last = [None; 2];
    let (mut over, mut turns, mut long) = ([(0.0f32, 0.0f32, Default::default()); 2], [(0.0f32, 0.0f32); 2], [0u32; 2]);
    let trace = std::env::var("TRACE").ok().map(|v| v.split_once('-').map(|(a, b)| (a.parse::<f32>().unwrap(), b.parse::<f32>().unwrap())).unwrap());
    let frames = ((act.intro_len + act.idle_len + 2.0) * 60.0) as u32;
    for n in 0..frames {
        p.advance(1.0 / 60.0);
        let t = n as f32 / 60.0;
        for k in 0..2 {
            let w = p.rig.wrist(&p.skel, k);
            if w.over() > over[k].0 {
                over[k] = (w.over(), t, w);
            }
            if trace.as_ref().is_some_and(|w| (w.0..w.1).contains(&t)) {
                println!("{t:.2} {k} {w:.0?} {:.2?}", p.frame.hands[k]);
            }
            long[k] += u32::from(w.over() > OVER);
            let q = p.rig.part(&p.skel, [orbiters_character::rig::Part::HandL, orbiters_character::rig::Part::HandR][k]).1;
            if let Some(was) = last[k].replace(q) {
                let by = q.angle_between(was).to_degrees();
                if by > turns[k].0 {
                    turns[k] = (by, t);
                }
            }
        }
    }
    for k in 0..2 {
        let hand = ["left", "right"][k];
        let (o, t, w) = over[k];
        let line = format!("{} {hand}: over {o:.0} at {t:.2} (turn {:.0}, fold {:.0}, side {:.0}, straight {:.1}), {:.1} s; turns {:.0} at {:.2}", act.id, w.turn, w.fold, w.side, w.straight, long[k] as f32 / 60.0, turns[k].0, turns[k].1);
        println!("{line}");
        if o > OVER || turns[k].0 > TURNS {
            found.push(line);
        }
    }
    found
}

fn all(name: &str, c: &Character) -> Vec<String> {
    let only = std::env::var("ONLY").ok();
    let one = player(c);
    std::thread::scope(|s| {
        let hands: Vec<_> = ACTS
            .iter()
            .filter(|a| only.as_ref().is_none_or(|o| o == a.id))
            .map(|a| {
                let mut p = one.again();
                s.spawn(move || worst(&mut p, a))
            })
            .collect();
        hands.into_iter().flat_map(|h| h.join().unwrap()).map(|l| format!("{name}: {l}")).collect()
    })
}

#[test]
fn hands_stay_the_right_way_round() {
    let mut found = vec![];
    for (name, b) in [("human", Build::HUMAN), ("digitigrade", Build::DIGITIGRADE), ("small", Build::SMALL), ("long arms", Build { arms: 1.35, scale: 1.7, chest: false, fingers: false, ..Build::HUMAN })] {
        found.extend(all(name, &character(b)));
    }
    if std::env::var("ONLY").is_ok() {
        found.extend(all("broad", &character(Build { girth: 1.4, shoulders: 1.2, arms_down: 0.9, ..Build::HUMAN })));
    }
    for f in std::env::var("CHARACTERS").unwrap_or_default().split(';').filter(|f| !f.is_empty()) {
        found.extend(all(f, &Character::read(&std::fs::read(f).unwrap()[..]).unwrap()));
    }
    assert!(found.is_empty(), "{} found\n{}", found.len(), found.join("\n"));
}
