//! The page's cards come, go and scroll while a character works on them: no arm jumps after them, and none is turned farther than it
//! may be.
use glam::{Vec2, Vec3};
use orbiters_character::acts::act;
use orbiters_character::ctx::Card;
use orbiters_character::made_up::{Build, character};
use orbiters_character::mesh::Model;
use orbiters_character::player::Player;
use orbiters_character::rig::{PARTS, Part, Rig};
use std::sync::Arc;

#[test]
fn cards_may_change_at_any_moment() {
    const DT: f32 = 1.0 / 60.0;
    for build in [Build::HUMAN, Build::SMALL, Build::DIGITIGRADE] {
        let c = character(build);
        let (rig, skel) = Rig::new(&c).unwrap();
        let model = Model::new(&c, &skel, &rig.faces, rig.floor).unwrap();
        let act = act("bit-crooked").unwrap();
        let mut p = Player::new(&c, Arc::new(rig), skel, model.binds, act);
        let own = PARTS.iter().position(|q| *q == Part::TailBase).unwrap_or(PARTS.len());
        for run in 0..12u32 {
            p.play(act);
            let (mut last, mut before): (Vec<Vec3>, Vec<f32>) = (vec![], vec![]);
            for i in 0..(60.0 * (act.intro_len + act.idle_len)) as u32 {
                let t = i as f32 * DT;
                // Every so often another number of them, elsewhere; and always on the move a little.
                let k = (t / 1.7) as u32 + run * 13;
                let any = |n: u32| ((k * 7 + n * 3) as f32 * 0.618_034).fract();
                let n = (any(0) * 4.0) as usize;
                p.ctx.around.cards = (0..n)
                    .map(|j| Card { mid: Vec2::new(-0.72 - 0.1 * any(1), 1.75 - 0.6 * j as f32 - 0.5 * any(2) + 0.05 * (t * 3.0).sin()), half: Vec2::new(0.37, 0.14 + 0.18 * any(3 + j as u32)), most: 1.5 + 5.0 * any(9) })
                    .collect();
                p.advance(DT);
                assert_eq!(p.frame.cards.len(), n);
                for (c, t) in p.ctx.around.cards.iter().zip(&p.frame.cards) {
                    assert!(t.turn.abs() <= 7.0 && t.turn.is_finite() && (0.0..=1.0).contains(&t.dust) && (0.0..=1.0).contains(&t.shine), "{c:?} {t:?}");
                }
                let u = p.rig.unit;
                let now: Vec<Vec3> = PARTS.iter().map(|&q| p.rig.part(&p.skel, q).0 / u).collect();
                if !last.is_empty() {
                    let step: Vec<f32> = now.iter().zip(&last).map(|(a, b)| a.distance(*b)).collect();
                    for (q, (d, b)) in step.iter().zip(&before).take(own).enumerate() {
                        assert!(*d < 0.11 || *d < b * 4.0 + 0.03, "{:?} jumps {d:.3} at {t:.2}, run {run}", PARTS[q]);
                    }
                    before = step;
                }
                last = now;
            }
        }
    }
}
