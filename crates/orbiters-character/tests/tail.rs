//! Where a tail hangs: beside the legs, seen from the front, and never between them.
use orbiters_character::acts::{Act, ACTS};
use orbiters_character::format::Character;
use orbiters_character::made_up::{character, Build};
use orbiters_character::mesh::Model;
use orbiters_character::player::Player;
use orbiters_character::rig::{Part, Rig};
use orbiters_character::touch::Spot;
use std::sync::Arc;

/// For how many of these seconds some of the tail is seen in the gap between the legs, and when that is first.
fn between(p: &mut Player, long: f32) -> (f32, f32) {
    let (mut seen, mut first) = (0, f32::NAN);
    // (A tail can have bones beyond where anything of it is seen.)
    let shown = (p.ctx.tail().unwrap().shown() + 1).min(p.rig.tails[0].len());
    let tail = p.rig.tails[0][..shown].to_vec();
    for _ in 0..(long * 30.0) as u32 {
        (0..2).for_each(|_| p.advance(1.0 / 60.0));
        let part = |q| p.rig.part(&p.skel, q).0;
        let legs = [[Part::ThighL, Part::ShinL, Part::FootL], [Part::ThighR, Part::ShinR, Part::FootR]].map(|l| l.map(part));
        // Across the picture, as the lens has it: what is behind the hips is nearer to the middle.
        let (eye, hips) = (p.frame.camera.eye() * p.rig.unit, part(Part::Hips).z);
        let across = |q: glam::Vec3| eye.x + (q.x - eye.x) * (eye.z - hips) / (eye.z - q.z);
        // Where that leg is at this height.
        let at = |l: &[glam::Vec3; 3], y: f32| {
            let (a, b) = if y > l[1].y { (l[0], l[1]) } else { (l[1], l[2]) };
            across(a + (b - a) * ((a.y - y) / (a.y - b.y).max(1e-3)).clamp(0.0, 1.0))
        };
        let crotch = legs[0][0].y.min(legs[1][0].y) - 0.12 * p.rig.unit;
        let hidden = 0.03 * p.rig.unit;
        let shows = tail.iter().skip(1).map(|&b| p.skel.world_pos(b)).any(|t| {
            let (l, r) = (at(&legs[0], t.y), at(&legs[1], t.y));
            t.y < crotch && across(t) > l.min(r) + hidden && across(t) < l.max(r) - hidden
        });
        seen += u32::from(shows);
        if shows && first.is_nan() {
            first = p.time;
        }
        if std::env::var("TRACE").is_ok_and(|a| a == p.act().id) {
            let t = &p.frame.pose.tail;
            let xs: Vec<String> = tail.iter().map(|&b| p.skel.world_pos(b)).map(|w| format!("{:.2}/{:.2}<{:.2}<{:.2}", w.y, at(&legs[0], w.y), w.x, at(&legs[1], w.y))).collect();
            println!("{:.1} {shows} side {:.0} sway {:.0} lift {:.0} hips {:.2} {xs:?}", p.time, t.side, t.sway, t.lift, p.frame.pose.hips.x);
        }
    }
    (seen as f32 / 30.0, first)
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
    // As it comes in, and for a whole round of what it does then.
    never(each(|_| true, |p| {
        p.play(p.act());
        between(p, p.act().intro_len + p.act().idle_len)
    }));
}

/// Nor when someone clicks on it, and it wags for that.
#[test]
fn nor_when_it_is_touched() {
    for id in [None, Some("tail-wags"), Some("shivers")] {
        never(each(|_| true, |p| {
            p.seek(p.act().intro_len + 2.0);
            p.touch.seed(5);
            let hit = p.aim(Spot::Tail);
            p.press(hit);
            if let Some(id) = id {
                p.touch.wish(id);
            }
            p.advance(1.0 / 60.0);
            p.let_go();
            between(p, 4.0)
        }));
    }
}

/// Nor after a hand has pulled it about: it is where it belongs as soon as it is let go of.
#[test]
fn nor_when_it_was_pulled() {
    never(each(|_| true, |p| {
        p.seek(p.act().intro_len + 2.0);
        p.touch.seed(5);
        let hit = p.aim(Spot::Tail);
        p.press(hit);
        for i in 1..84 {
            let t = i as f32 / 60.0;
            let at = p.aim(Spot::Tail).at;
            p.drag(at + glam::Vec3::new(0.5 * t.min(1.0), 0.25 * (t * 5.0).sin(), 0.3) * p.rig.unit);
            p.advance(1.0 / 60.0);
        }
        p.let_go();
        (0..30).for_each(|_| p.advance(1.0 / 60.0));
        between(p, 4.0)
    }));
}

fn never(all: Vec<(String, (f32, f32))>) {
    let found: Vec<String> = all.iter().filter(|(_, k)| k.0 > 0.0).map(|(who, (secs, first))| format!("{who}: {secs:.1} s, first at {first:.1}")).collect();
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
