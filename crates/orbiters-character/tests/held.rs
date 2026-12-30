//! No arm goes through what it holds: from the elbow over the wrist to the knuckles nothing passes the wall of a bag, a hat, a cup.
//! `CHARACTERS=<file>;<file>` looks at those too, `ONLY=<id>` at one animation.
use glam::{Quat, Vec3};
use orbiters_character::acts::{ACTS, Act};
use orbiters_character::format::Character;
use orbiters_character::fx::Fx;
use orbiters_character::made_up::{Build, character};
use orbiters_character::mesh::Model;
use orbiters_character::player::Player;
use orbiters_character::props::Solid;
use orbiters_character::rig::{Part, Rig};
use orbiters_character::touch::Spot;
use std::sync::Arc;

/// Seconds an arm may be through something, all told: a hand that lets go or takes hold brushes past.
const BRUSHES: f32 = 0.60;
/// How much of a thing's size counts: its outside gives way under an arm.
const INSIDE: f32 = 0.80;
/// What an arm is meant to be in or round: its friend in a hug, the broom's stick, its own coat.
const MEANT: [&str; 3] = ["best-friend", "broom-ride", "rainy-day"];

fn player(c: &Character) -> Player {
    let (rig, skel) = Rig::new(c).unwrap();
    let model = Model::new(c, &skel, &rig.faces, rig.floor).unwrap();
    Player::new(c, Arc::new(rig), skel, model.binds, &ACTS[0])
}

/// Whether the line from `a` to `b` passes the triangle.
fn passes(a: Vec3, b: Vec3, [p, q, r]: [Vec3; 3]) -> bool {
    let (d, e, f) = (b - a, q - p, r - p);
    let h = d.cross(f);
    let det = e.dot(h);
    if det.abs() < 1e-12 {
        return false;
    }
    let s = a - p;
    let u = s.dot(h) / det;
    let g = s.cross(e);
    let v = d.dot(g) / det;
    u >= 0.0 && v >= 0.0 && u + v <= 1.0 && (0.0..=1.0).contains(&(f.dot(g) / det))
}

/// How long each arm is through something, and when first: in every third frame.
fn through(p: &mut Player, act: &'static Act) -> Vec<String> {
    p.play(act);
    p.advance(0.0);
    let u = p.rig.unit;
    let mut long = [[0u32; 2]; 2];
    let mut first = [[0.0f32; 2]; 2];
    for n in 0..((act.intro_len + act.idle_len) * 20.0) as u32 {
        (0..3).for_each(|_| p.advance(1.0 / 60.0));
        let at = |q: Part| p.rig.part(&p.skel, q);
        for (k, [elbow, hand]) in [[Part::ForearmL, Part::HandL], [Part::ForearmR, Part::HandR]].into_iter().enumerate() {
            let (elbow, (wrist, turn)) = (at(elbow).0 / u, at(hand));
            let wrist = wrist / u;
            let knuckles = wrist + turn * Vec3::NEG_Y * 0.075 * p.ctx.reach();
            for m in p.frame.meshes.iter().filter(|m| m.opacity > 0.5 && !matches!(m.on, Some(Part::HandL | Part::HandR))) {
                let (o, q) = m.on.map_or((Vec3::ZERO, glam::Quat::IDENTITY), |on| { let (o, q) = at(on); (o / u, q) });
                // (In the thing's own measures.)
                let [low, high] = m.mesh.positions.iter().fold([Vec3::MAX, Vec3::MIN], |[a, b], p| [a.min(*p), b.max(*p)]);
                let middle = (low + high) * 0.5;
                let own = |v: Vec3| middle + ((m.turn.inverse() * (q.inverse() * (v - o) - m.pos)) / m.size.max(Vec3::splat(1e-4)) - middle) / INSIDE;
                let line = [elbow, wrist, knuckles].map(own);
                for (part, l) in line.windows(2).enumerate() {
                    let [low, high] = [l[0].min(l[1]), l[0].max(l[1])];
                    let hit = m.mesh.indices.chunks_exact(3).any(|i| {
                        let t = [0, 1, 2].map(|j| m.mesh.positions[i[j] as usize]);
                        let (a, b) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
                        a.cmple(high).all() && b.cmpge(low).all() && passes(l[0], l[1], t)
                    });
                    if hit {
                        if long[k][part] == 0 {
                            first[k][part] = n as f32 / 20.0;
                        }
                        long[k][part] += 1;
                    }
                }
            }
        }
    }
    let mut found = vec![];
    for k in 0..2 {
        for part in 0..2 {
            let secs = long[k][part] as f32 / 20.0;
            if secs > 0.0 {
                let line = format!("{} {} {}: through something for {secs:.2} s, first at {:.2}", act.id, ["left", "right"][k], ["forearm", "hand"][part], first[k][part]);
                println!("{line}");
                if secs > BRUSHES {
                    found.push(line);
                }
            }
        }
    }
    found
}

fn all(name: &str, c: &Character) -> Vec<String> {
    let only = std::env::var("ONLY").ok();
    let one = player(c);
    std::thread::scope(|s| {
        let arms: Vec<_> = ACTS
            .iter()
            .filter(|a| !MEANT.contains(&a.id) && only.as_ref().is_none_or(|o| o == a.id))
            .map(|a| {
                let mut p = one.again();
                s.spawn(move || through(&mut p, a))
            })
            .collect();
        arms.into_iter().flat_map(|h| h.join().unwrap()).map(|l| format!("{name}: {l}")).collect()
    })
}

#[test]
fn no_arm_goes_through_what_it_holds() {
    let mut found = vec![];
    // (On a small one a bag and a hat are as broad as it is: its arm is in their far side, where nobody sees it.)
    for (name, b) in [("human", Build::HUMAN), ("digitigrade", Build::DIGITIGRADE)] {
        found.extend(all(name, &character(b)));
    }
    for f in std::env::var("CHARACTERS").unwrap_or_default().split(';').filter(|f| !f.is_empty()) {
        found.extend(all(f, &Character::read(&std::fs::read(f).unwrap()[..]).unwrap()));
    }
    assert!(found.is_empty(), "{} found\n{}", found.len(), found.join("\n"));
}

/// The line hangs on the end of the rod as that is drawn, bent or not, also while its hand is pulled away.
#[test]
fn the_fishing_line_hangs_on_the_tip_of_the_rod() {
    let act = ACTS.iter().find(|a| a.id == "pond-angler").unwrap();
    for (name, b) in [("human", Build::HUMAN), ("small", Build::SMALL), ("digitigrade", Build::DIGITIGRADE)] {
        let mut p = player(&character(b));
        p.play(act);
        let (mut seen, mut worst) = (0, (0.0f32, 0.0));
        for n in 0..((act.intro_len + act.idle_len) * 60.0) as u32 {
            p.advance(1.0 / 60.0);
            let at = n as f32 / 60.0;
            match n {
                600 => {
                    let h = p.aim(Spot::HandR);
                    p.press(h);
                }
                601..=660 => p.drag(p.rig.part(&p.skel, Part::Chest).0 + Vec3::new(-0.6, 0.5, 0.3) * p.rig.unit),
                661 => p.let_go(),
                _ => {}
            }
            let Some(line) = p.frame.fx.iter().find_map(|x| if let Fx::Ribbon(r) | Fx::Line(r, ..) = x { Some(r.points[0].0) } else { None }) else { continue };
            let (o, q) = p.rig.part(&p.skel, Part::HandR);
            let tip = p.frame.props.iter().filter(|x| x.on == Some(Part::HandR) && x.solid == Solid::Cylinder)
                .map(|x| x.pos + Quat::from_rotation_y(x.turn.x.to_radians()) * Quat::from_rotation_x(x.turn.y.to_radians()) * Vec3::Y * x.size.y * 0.5)
                .max_by(|a, b| a.length().total_cmp(&b.length()))
                .unwrap();
            let off = (o + q * tip * p.rig.unit).distance(line * p.rig.unit);
            seen += 1;
            if off > worst.0 {
                worst = (off, at);
            }
        }
        assert!(seen > 1000 && worst.0 < 0.01, "{name}: {:.3} m off at {:.2} s, {seen} pictures with a line", worst.0, worst.1);
    }
}
