//! An elbow is a hinge: in every animation, under every touch and pull, the forearm folds toward the front of its upper arm, never
//! beside it, never backward, never too far, and in the animations the shoulder has that front no further round than one turns.
//! `CHARACTERS=<file>;<file>` looks at those too, `ONLY=<id>` at one animation.
use glam::Vec3;
use orbiters_character::acts::{ACTS, Act};
use orbiters_character::format::Character;
use orbiters_character::made_up::{Build, character};
use orbiters_character::mesh::Model;
use orbiters_character::player::Player;
use orbiters_character::rig::Rig;
use orbiters_character::touch::{Spot, common};
use std::sync::Arc;

fn player(c: &Character) -> Player {
    let (rig, skel) = Rig::new(c).unwrap();
    let model = Model::new(c, &skel, &rig.faces, rig.floor).unwrap();
    Player::new(c, Arc::new(rig), skel, model.binds, &ACTS[0])
}

/// What an elbow does at most, degrees: beside its upper arm's front and behind it, folded, and how far the shoulder turns it past what one does.
/// Where a hand throws an arm about, the shoulder may be anywhere for a moment.
const ALONE: Most = [("beside", 50.0), ("back", 1.0), ("folded", 151.0), ("turned past what a shoulder does", 14.0)];
const TOUCHED: Most = [("beside", 60.0), ("back", 17.0), ("folded", 156.0), ("turned past what a shoulder does", 181.0)];
type Most = [(&'static str, f32); 4];

/// The worst of each, and where it was.
#[derive(Default)]
struct Worst([(f32, String); 4]);
impl Worst {
    fn see(&mut self, p: &Player, what: &dyn Fn() -> String) {
        let shown = p.frame.skin.opacity > 0.05 && p.frame.skin.dissolve < 0.95 && p.frame.root.size > -0.9;
        for k in (0..2).filter(|_| shown) {
            let e = p.rig.elbow(&p.skel, k);
            for (w, v) in self.0.iter_mut().zip([e.beside, e.back, e.bend, e.past]) {
                if v > w.0 {
                    *w = (v, format!("{} of the {} arm: {e:.0?}", what(), ["left", "right"][k]));
                }
            }
        }
    }
    fn past(self, most: Most, name: &str) -> Vec<String> {
        let all = self.0.into_iter().zip(most);
        all.map(|((v, at), (what, most))| (v > most, format!("{name}: {what} {v:.0}, at {at}"))).inspect(|l| println!("{}", l.1)).filter(|l| l.0).map(|l| l.1).collect()
    }
}

fn acts() -> impl Iterator<Item = &'static Act> {
    let only = std::env::var("ONLY").ok();
    ACTS.iter().filter(move |a| only.as_ref().is_none_or(|o| o == a.id))
}

fn all(name: &str, c: &Character) -> Vec<String> {
    let one = player(c);
    std::thread::scope(|s| {
        let all: Vec<_> = acts().map(|act| {
            let mut p = one.again();
            s.spawn(move || {
                let mut w = Worst::default();
                p.play(act);
                p.advance(0.0);
                for n in 0..((act.intro_len + act.idle_len + 1.0) * 60.0) as u32 {
                    p.advance(1.0 / 60.0);
                    w.see(&p, &|| format!("{:.2}", n as f32 / 60.0));
                }
                let mut found = w.past(ALONE, &format!("{name}, {}", act.id));
                let mut w = Worst::default();
                let own: Vec<_> = p.frame.touched.reactions.iter().filter(|r| r.nth[0] != u32::MAX).map(|r| r.id).collect();
                for (n, id) in own.into_iter().chain(common()).enumerate() {
                    let at = act.intro_len + act.idle_len * ((n * 37 + 11) as f32 * 0.618_034).fract();
                    p.play(act);
                    p.time = at;
                    p.advance(0.0);
                    p.touch.wish(id);
                    p.touch.seed(n as u32);
                    let h = p.aim([Spot::Chest, Spot::HandL, Spot::HandR, Spot::ShoulderL][n % 4]);
                    p.press(h);
                    for i in 0..200 {
                        if i == 5 {
                            p.let_go();
                        }
                        p.advance(1.0 / 60.0);
                        w.see(&p, &|| format!("{id} at {at:.2} + {:.2}", i as f32 / 60.0));
                    }
                }
                found.extend(w.past(TOUCHED, &format!("{name}, {}, touched", act.id)));
                let mut w = Worst::default();
                for (n, spot) in [Spot::HandL, Spot::HandR, Spot::ArmL, Spot::ArmR].into_iter().enumerate() {
                    for d in 0..14 {
                        // Up, down, across, to the front, behind, and between those.
                        let by = match d {
                            0..6 => [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z][d],
                            _ => Vec3::new([1.0, -1.0][d & 1], [1.0, -1.0][d >> 1 & 1], [1.0, -1.0][d >> 2 & 1]).normalize(),
                        };
                        let at = act.intro_len + act.idle_len * ((n * 14 + d) as f32 * 0.618_034).fract();
                        p.play(act);
                        p.time = at;
                        p.advance(0.0);
                        let h = p.aim(spot);
                        p.press(h);
                        for i in 0..150 {
                            if i < 80 {
                                p.drag(h.at + by * p.rig.unit * 0.8 * (i as f32 / 40.0).min(1.0));
                            } else if i == 80 {
                                p.let_go();
                            }
                            p.advance(1.0 / 60.0);
                            w.see(&p, &|| format!("{spot:?} by {by:.1} at {at:.2} + {:.2}", i as f32 / 60.0));
                        }
                    }
                }
                found.extend(w.past(TOUCHED, &format!("{name}, {}, pulled", act.id)));
                found
            })
        }).collect();
        all.into_iter().flat_map(|h| h.join().unwrap()).collect()
    })
}

#[test]
fn elbows_fold_as_elbows_do() {
    let mut found = vec![];
    for (name, b) in [("human", Build::HUMAN), ("digitigrade", Build::DIGITIGRADE)] {
        found.extend(all(name, &character(b)));
    }
    for f in std::env::var("CHARACTERS").unwrap_or_default().split(';').filter(|f| !f.is_empty()) {
        found.extend(all("own", &Character::read(&std::fs::read(f).unwrap()[..]).unwrap()));
    }
    assert!(found.is_empty(), "{} found\n{}", found.len(), found.join("\n"));
}
