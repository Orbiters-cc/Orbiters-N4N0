//! A character that is told what to do as it goes, and one whose stage is moved under it.
use glam::Vec3;
use orbiters_character::acts::act;
use orbiters_character::made_up::{Build, character};
use orbiters_character::mesh::Model;
use orbiters_character::player::Player;
use orbiters_character::rig::{Part, Rig};
use std::sync::Arc;

fn player() -> Player {
    let c = character(Build::DIGITIGRADE);
    let (rig, skel) = Rig::new(&c).unwrap();
    let model = Model::new(&c, &skel, &rig.faces, rig.floor).unwrap();
    Player::new(&c, Arc::new(rig), skel, model.binds, act("stroll-in").unwrap())
}

const PARTS: [Part; 5] = [Part::Head, Part::HandL, Part::TailMid, Part::TailTip, Part::EarTipL];

#[test]
fn a_frame_made_live_plays_as_an_animation_does() {
    let (mut a, mut b) = (player(), player());
    let stroll = act("stroll-in").unwrap();
    // (Past the intro, where the mouse near its face counts alike.)
    for k in 0..200 {
        let t = 4.5 + k as f32 / 60.0;
        for p in [&mut a, &mut b] {
            p.advance_with(1.0 / 60.0, |ctx| stroll.frame_at(ctx, t));
        }
    }
    for p in PARTS {
        assert!(a.rig.part(&a.skel, p).0.distance(b.rig.part(&b.skel, p).0) < 1e-6);
    }
    let mut own = player();
    own.play(stroll);
    own.seek(4.5 + 199.0 / 60.0);
    for p in [Part::Head, Part::HandL] {
        let (x, y) = (a.rig.part(&a.skel, p).0, own.rig.part(&own.skel, p).0);
        assert!(x.distance(y) < 0.02 * a.rig.unit, "{p:?}: {x} {y}");
    }
}

/// The ground it stands on goes a long way at once, and its tail does not know.
#[test]
fn a_stage_that_is_moved_is_not_felt() {
    let (mut a, mut b) = (player(), player());
    let stroll = act("stroll-in").unwrap();
    let mut moved = Vec3::ZERO;
    for k in 0..240 {
        let t = 0.4 + k as f32 / 60.0;
        a.advance_with(1.0 / 60.0, |ctx| stroll.frame_at(ctx, t));
        if k % 50 == 20 {
            let by = Vec3::new(3.0, -1.5, 0.5) * if k % 100 == 20 { 1.0 } else { -0.4 };
            b.carry(by);
            moved += by;
        }
        let u = b.rig.unit;
        b.advance_with(1.0 / 60.0, |ctx| {
            let mut f = stroll.frame_at(ctx, t);
            f.root.pos += moved / u;
            f.look.at += moved / u;
            f.feet.iter_mut().for_each(|f| f.pos += moved / u);
            f
        });
        for p in PARTS {
            let (x, y) = (a.rig.part(&a.skel, p).0, b.rig.part(&b.skel, p).0 - moved);
            assert!(x.distance(y) < 2e-3, "{p:?} at {k}: {x} {y}");
        }
    }
    let ago = b.part_at(Part::Head, 0.3).0 - moved;
    assert!(ago.distance(a.part_at(Part::Head, 0.3).0) < 2e-3);
}
