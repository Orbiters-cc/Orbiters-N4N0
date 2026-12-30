//! A towel round its neck: it lies on the fur whatever is done to the avatar, and is never in it.
use glam::Vec3;
use orbiters_character::acts::act;
use orbiters_character::cloth::{Skin, check::Flesh};
use orbiters_character::format::Character;
use orbiters_character::made_up::{Build, character};
use orbiters_character::mesh::Model;
use orbiters_character::player::Player;
use orbiters_character::rig::{Part, Rig};
use orbiters_character::touch::{Spot, common};
use std::sync::Arc;

fn dressed(c: &Character) -> (Player, Flesh) {
    let (rig, skel) = Rig::new(c).unwrap();
    let model = Model::new(c, &skel, &rig.faces, rig.floor).unwrap();
    let body = Skin::new(&model, &rig, &skel);
    assert!(body.is_some(), "no skin found on it");
    let flesh = Flesh::new(&model, &rig, &skel);
    let mut p = Player::new(c, Arc::new(rig), skel, model.binds, act("rainy-day").unwrap());
    p.has_body(body);
    (p, flesh)
}
fn points(p: &Player) -> Vec<Vec3> {
    p.cloth().expect("it has no towel on").points().iter().map(|p| Vec3::from(*p)).collect()
}
fn apart(a: &[Vec3], b: &[Vec3]) -> (f32, f32) {
    let d: Vec<f32> = a.iter().zip(b).map(|(a, b)| a.distance(*b)).collect();
    (d.iter().sum::<f32>() / d.len() as f32, d.iter().copied().fold(0.0, f32::max))
}

/// Its own reactions to a touch in the rain; the others are everybody's.
const OWN: [&str; 6] = ["shakes-the-water-off", "hides-in-its-towel", "dries-its-neck", "a-drop-on-its-nose", "tugs-its-towel-tight", "shivers"];

/// Clicked and pulled in every way: how deep it gets and how long it is drawn, at worst, and in what.
fn handled(c: &Character, deepest: f32, longest: f32) {
    let v = Vec3::new;
    let clicks = OWN.into_iter().chain(common()).map(|id| (id, Spot::Chest, Vec3::ZERO));
    let pulls = [
        ("", Spot::HandR, v(0.55, 0.15, 0.25)),
        ("", Spot::HandL, v(-0.6, 0.1, 0.2)),
        ("", Spot::HandR, v(-0.4, 0.4, 0.2)),
        ("", Spot::HandL, v(0.1, -0.6, 0.1)),
        ("", Spot::Head, v(0.1, -0.35, 0.35)),
        ("", Spot::Head, v(0.5, 0.0, -0.2)),
        ("", Spot::Tail, v(-0.9, 0.1, -0.3)),
        ("", Spot::Chest, v(0.2, 0.0, 0.7)),
    ];
    let does: Vec<_> = clicks.chain(pulls).collect();
    let found: Vec<String> = std::thread::scope(|s| {
        let parts: Vec<_> = does
            .chunks(does.len().div_ceil(6))
            .map(|does| {
                s.spawn(move || {
                    let (mut p, mut flesh) = dressed(c);
                    let u = p.rig.unit;
                    p.seek(8.6);
                    let mut found = vec![];
                    for (id, spot, by) in does {
                        let hit = p.aim(*spot);
                        p.press(hit);
                        if !id.is_empty() {
                            p.touch.wish(id);
                        }
                        let (mut deep, mut long, mut tight) = ((0.0f32, 0), 0.0f32, (0, (0, 0)));
                        for i in 0..150 {
                            if *by != Vec3::ZERO && i < 60 {
                                let x = (i as f32 / 40.0).min(1.0);
                                p.drag(hit.at + *by * u * x * x * (3.0 - 2.0 * x));
                            }
                            if i == if *by == Vec3::ZERO { 5 } else { 60 } {
                                p.let_go();
                            }
                            p.advance(1.0 / 60.0);
                            let l = p.cloth().unwrap().stretch();
                            assert!(l.is_finite());
                            if l > long {
                                (long, tight) = (l, (i, p.cloth().unwrap().stretched()));
                            }
                            if i % 13 == 0 {
                                let d = flesh.look(&p).unwrap().deep;
                                if d > deep.0 {
                                    deep = (d, i);
                                }
                            }
                        }
                        // Still round its neck: its middle is behind that.
                        let (at, turn) = p.rig.part(&p.skel, Part::UpperChest);
                        let cloth = points(&p);
                        let n = p.cloth().unwrap().sheet().across;
                        let middle = cloth[17 * n..19 * n].iter().sum::<Vec3>() / (2 * n) as f32;
                        let ahead = (turn.inverse() * (middle - at / u)).z;
                        if ahead > 0.02 {
                            found.push(format!("{id} {spot:?} {by:.1}: it has come off its neck, {ahead:.3}"));
                            p.seek(8.6);
                        }
                        println!("{id} {spot:?} {by:.1}: {:.4} deep at {}, {long:.2} too long at {tight:?}, {ahead:.3} ahead", deep.0, deep.1);
                        if deep.0 > deepest || long > longest {
                            found.push(format!("{id} {spot:?} {by:.1}: {:.4} deep after {:.2} s, {long:.2} too long", deep.0, deep.1 as f32 / 60.0));
                        }
                    }
                    found
                })
            })
            .collect();
        parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
    });
    assert!(found.is_empty(), "{}", found.join("\n"));
}
#[test]
fn it_never_sinks_into_a_human() {
    handled(&character(Build::HUMAN), 0.025, 2.0);
}
#[test]
fn it_never_sinks_into_a_digitigrade() {
    handled(&character(Build::DIGITIGRADE), 0.02, 2.0);
}
/// (Between its big chin and its shoulders there is less room than a towel is thick.)
#[test]
fn it_never_sinks_into_a_small_one() {
    handled(&character(Build::SMALL), 0.03, 2.0);
}
/// An avatar's file somewhere on this computer.
#[test]
fn it_never_sinks_into_the_avatar_asked_for() {
    if let Some(f) = std::env::var_os("ORBITERS_TEST_AVATAR") {
        handled(&Character::read(&std::fs::read(f).unwrap()).unwrap(), 0.004, 2.0);
    }
}

#[test]
fn however_it_gets_there_it_hangs_there() {
    let (mut p, mut flesh) = dressed(&character(Build::HUMAN));
    p.seek(10.0);
    let there = points(&p);
    let mut fine = |p: &Player, what: &str, there: &[Vec3], near: f32| {
        let d = flesh.look(p).unwrap();
        let far = apart(&points(p), there);
        println!("{what}: {:.4} deep, {:.2} too long, {:.3} off, {:.3} at most", d.deep, d.stretch, far.0, far.1);
        assert!(d.deep < 0.004 && d.stretch < 0.6 && far.0 < near, "{what}: {:.4} deep, {:.2} too long, {far:?} off", d.deep, d.stretch);
    };
    // Again, from elsewhere.
    p.seek(17.0);
    p.seek(10.0);
    fine(&p, "again", &there, 1e-3);
    // The whole way from the start.
    p.play(act("rainy-day").unwrap());
    for _ in 0..600 {
        p.advance(1.0 / 60.0);
    }
    fine(&p, "played", &there, 0.04);
    // A pause, and a longer one.
    for pause in [0.1, 0.3, 4.0, 15.0] {
        p.advance(pause);
        let at = points(&p);
        fine(&p, "after a pause", &at, 1.0);
        p.advance(1.0 / 60.0);
        fine(&p, "and on", &at, 0.01);
    }
    // The stage under it is moved.
    let at = points(&p);
    let by = Vec3::new(3.0, 0.0, -1.0);
    let (long, u) = (p.cloth().unwrap().stretch(), p.rig.unit);
    p.carry(by * u);
    let moved: Vec<Vec3> = at.iter().map(|p| *p + by).collect();
    assert!(apart(&points(&p), &moved).1 < 1e-4 && (p.cloth().unwrap().stretch() - long).abs() < 1e-3);
}

#[test]
fn it_is_the_same_at_any_frame_rate() {
    let c = character(Build::HUMAN);
    let run = |fps: u32| {
        let (mut p, _) = dressed(&c);
        p.advance(0.0);
        let mut seen = vec![];
        for i in 1..=fps * 14 {
            if i == fps * 9 {
                let hit = p.aim(Spot::Head);
                p.press(hit);
                p.touch.wish("shakes-the-water-off");
            }
            if i == fps * 9 + fps / 10 {
                p.let_go();
            }
            p.advance(1.0 / fps as f32);
            if i % (fps / 2) == 0 && i > fps * 7 {
                seen.push(points(&p));
            }
        }
        seen
    };
    let all: Vec<Vec<Vec<Vec3>>> = std::thread::scope(|s| {
        let r: Vec<_> = [60, 30, 90, 144].map(|f| s.spawn(move || run(f))).into_iter().collect();
        r.into_iter().map(|r| r.join().unwrap()).collect()
    });
    for (fps, other) in [30, 90, 144].iter().zip(&all[1..]) {
        for (i, (a, b)) in all[0].iter().zip(other).enumerate() {
            let far = apart(a, b);
            println!("{fps} at {:.1}: {:.4} off, {:.4} at most", 7.5 + i as f32 * 0.5, far.0, far.1);
            assert!(far.0 < 0.03, "{fps} pictures a second, {:.1} s: {far:?} off", 7.5 + i as f32 * 0.5);
        }
    }
}

/// Left alone it moves only as the body breathes: nothing trembles.
#[test]
fn it_hangs_still() {
    let own = std::env::var("CHARACTERS").unwrap_or_default();
    let own = own.split(';').filter(|f| !f.is_empty()).map(|f| Character::read(&std::fs::read(f).unwrap()[..]).unwrap());
    for c in [Build::HUMAN, Build::SMALL, Build::DIGITIGRADE].map(character).into_iter().chain(own) {
        let (mut p, _) = dressed(&c);
        p.seek(10.0);
        let mut last = [points(&p), points(&p)];
        let mut jerks = vec![];
        // (Until it rubs its neck.)
        for i in 0..54 {
            p.advance(1.0 / 60.0);
            let now = points(&p);
            if i > 3 {
                jerks.push(now.iter().zip(&last[1]).zip(&last[0]).map(|((a, b), c)| (*a - 2.0 * *b + *c).length()).fold(0.0, f32::max));
            }
            last.rotate_left(1);
            last[1] = now;
        }
        jerks.sort_by(f32::total_cmp);
        println!("trembles by {:.5}, {:.5} at most", jerks[jerks.len() / 2], jerks[jerks.len() - 1]);
        assert!(jerks[jerks.len() / 2] < 0.004 && jerks[jerks.len() - 1] < 0.016, "{:.4}, {:.4} at most", jerks[jerks.len() / 2], jerks[jerks.len() - 1]);
    }
}
