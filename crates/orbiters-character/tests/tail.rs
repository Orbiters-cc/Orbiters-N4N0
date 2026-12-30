//! Where a tail hangs: whoever stands has it beside the legs, seen from the front, and not between them.
use orbiters_character::acts::{Act, ACTS};
use orbiters_character::format::Character;
use orbiters_character::made_up::{character, Build};
use orbiters_character::mesh::Model;
use orbiters_character::player::Player;
use orbiters_character::rig::{Part, Rig};
use std::sync::Arc;

/// Those whose legs are not under them: they sit, lie or crouch, and the tail is over or behind what they are on.
const SITS: [&str; 4] = ["window-seat", "cloud-nap", "broom-ride", "red-dot"];

/// How much of the time in its idle some of the tail is seen in the gap between the legs of someone who stands.
fn between(p: &mut Player) -> f32 {
    let (from, long) = (p.act().intro_len + 1.0, p.act().idle_len);
    p.seek(from);
    let (mut seen, mut all) = (0, 0);
    let tail = p.rig.tails[0].clone();
    for _ in 0..(long * 10.0) as u32 {
        (0..6).for_each(|_| p.advance(1.0 / 60.0));
        let part = |q| p.rig.part(&p.skel, q).0;
        let legs = [[Part::ThighL, Part::ShinL, Part::FootL], [Part::ThighR, Part::ShinR, Part::FootR]].map(|l| l.map(part));
        // Where that leg is at this height, across the picture.
        let at = |l: &[glam::Vec3; 3], y: f32| {
            let (a, b) = if y > l[1].y { (l[0], l[1]) } else { (l[1], l[2]) };
            a.x + (b.x - a.x) * ((a.y - y) / (a.y - b.y).max(1e-3)).clamp(0.0, 1.0)
        };
        let crotch = legs[0][0].y.min(legs[1][0].y) - 0.12 * p.rig.unit;
        let hidden = 0.03 * p.rig.unit;
        let shows = tail.iter().skip(1).map(|&b| p.skel.world_pos(b)).any(|t| {
            let (l, r) = (at(&legs[0], t.y), at(&legs[1], t.y));
            t.y < crotch && t.x > l.min(r) + hidden && t.x < l.max(r) - hidden
        });
        seen += u32::from(shows);
        if std::env::var("TRACE").is_ok_and(|a| a == p.act().id) {
            let t = &p.frame.pose.tail;
            let xs: Vec<String> = tail.iter().map(|&b| p.skel.world_pos(b)).map(|w| format!("{:.2}/{:.2}<{:.2}<{:.2}", w.y, at(&legs[0], w.y), w.x, at(&legs[1], w.y))).collect();
            println!("{:.1} {shows} side {:.0} sway {:.0} lift {:.0} hips {:.2} {xs:?}", p.time, t.side, t.sway, t.lift, p.frame.pose.hips.x);
        }
        all += 1;
    }
    seen as f32 / all as f32
}

/// The one built here, and with `CHARACTERS=a;b` those files too.
fn bodies() -> Vec<(String, Character)> {
    let mut all = vec![("digitigrade".to_owned(), character(Build::DIGITIGRADE))];
    for f in std::env::var("CHARACTERS").unwrap_or_default().split(';').filter(|f| !f.is_empty()) {
        all.push((f.to_owned(), Character::read(&std::fs::read(f).unwrap()[..]).unwrap()));
    }
    all
}

/// What `look` says of each animation on each body.
fn each<T: Send>(acts: impl Fn(&Act) -> bool, look: impl Fn(&mut Player) -> T + Sync) -> Vec<(String, T)> {
    let mut found = vec![];
    for (name, c) in bodies() {
        let (rig, skel) = Rig::new(&c).unwrap();
        if rig.tails.is_empty() {
            continue;
        }
        let model = Model::new(&c, &skel, &rig.faces, rig.floor).unwrap();
        let (rig, look) = (Arc::new(rig), &look);
        found.extend(std::thread::scope(|s| {
            let all: Vec<_> = ACTS
                .iter()
                .filter(|a| acts(a))
                .map(|a| {
                    let mut p = Player::new(&c, rig.clone(), skel.clone(), model.binds.clone(), a);
                    s.spawn(move || look(&mut p))
                })
                .collect();
            let ids = ACTS.iter().filter(|a| acts(a)).map(|a| format!("{name}, {}", a.id));
            ids.zip(all.into_iter().map(|h| h.join().unwrap())).collect::<Vec<_>>()
        }));
    }
    found
}

#[test]
fn a_tail_hangs_beside_the_legs() {
    let all = each(|a| !SITS.contains(&a.id), between);
    all.iter().for_each(|(who, k)| println!("{who}: {:.0} %", k * 100.0));
    let found: Vec<String> = all.iter().filter(|(_, k)| *k > 0.12).map(|(who, k)| format!("{who}: {:.0} % of the time", k * 100.0)).collect();
    assert!(found.is_empty(), "the tail shows between the legs\n{}", found.join("\n"));
}

/// An idle that begins again is the same one, and the tail's own life goes on: without it the tail would be where it was.
#[test]
fn a_tail_has_a_life_of_its_own() {
    let all = each(|_| true, |p| {
        let (from, long) = (p.act().intro_len + 1.0, p.act().idle_len);
        let tail = |p: &Player| p.frame.pose.tail.parts.map(|t| t[1]);
        p.seek(from);
        let first = tail(p);
        let steps = (long * 60.0).round() as u32;
        (0..steps).for_each(|_| p.advance(long / steps as f32));
        first.iter().zip(tail(p)).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
    });
    let dead: Vec<_> = all.iter().filter(|(_, off)| *off < 0.5).collect();
    assert!(dead.is_empty(), "the tail does only what the animation says: {dead:?}");
}
