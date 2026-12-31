//! The PhysBone solver on small made-up chains. What it was fitted against, captures of real ones in Unity, stays with
//! the avatar they are of (`src/physbone.rs` says what was compared).
use glam::{Quat, Vec3};
use orbiters_character::physbone::PhysBoneChain;
use orbiters_character::physdata::PhysBoneSettings;
use orbiters_character::skeleton::Skeleton;
use std::sync::Arc;

fn rig() -> (orbiters_character::skeleton::Skeleton, PhysBoneSettings) {
    let sk = orbiters_character::skeleton::Skeleton::new(
        vec!["avatar".into(), "joint".into(), "tip".into()],
        vec![-1, 0, 1],
        vec![Vec3::ZERO, Vec3::ZERO, Vec3::Y],
        vec![Quat::IDENTITY; 3],
        vec![Vec3::ONE; 3],
    );
    let cfg = PhysBoneSettings { enabled: true, root: 1, version: 1, pull: 0.25, spring: 0.4, allow_grabbing: 1, grab_movement: 1., ..Default::default() };
    (sk, cfg)
}

#[test]
fn interpolates_at_144_hz_without_advancing_the_fixed_clock() {
    fn sample(rate: usize) -> Vec<Vec3> {
        let (mut sk, cfg) = rig();
        let mut chain = PhysBoneChain::new(cfg.clone(), Arc::new([]), &sk);
        let mut out = Vec::new();
        for i in 1..=rate {
            sk.reset_pose();
            sk.local_pos[0].x = i as f32 / rate as f32;
            sk.update_world();
            chain.step(&mut sk, 1. / rate as f32);
            out.push(sk.world_pos(2) - sk.world_pos(1));
        }
        out
    }
    let a = sample(60);
    let b = sample(144);
    // Linear root motion has the same inputs at every shared tick.
    for i in 1..=12 {
        assert!(a[5 * i - 1].distance(b[12 * i - 1]) < 1e-5);
    }
    assert!(b[..8].windows(2).all(|p| p[0].distance(p[1]) > 1e-5));
}

#[test]
fn grab_respects_angle_and_stretch_then_a_teleport_clears_history() {
    let (mut sk, mut cfg) = rig();
    cfg.limit_type = 1;
    cfg.max_angle_x = 30.;
    cfg.max_stretch = 0.2;
    let mut c = PhysBoneChain::new(cfg.clone(), Arc::new([]), &sk);
    c.grab(Some((1, Vec3::X * 3.)));
    c.step(&mut sk, 1. / 60.);
    assert!((sk.world_pos(2).length() - 1.2).abs() < 0.0001);
    assert!((sk.world_pos(2).angle_between(Vec3::Y).to_degrees() - 30.).abs() < 0.001);
    sk.reset_pose();
    sk.local_pos[0].x = 100.;
    sk.update_world();
    c.step(&mut sk, 1. / 60.);
    c.step(&mut sk, 1. / 60.);
    assert_eq!(sk.world_pos(2), Vec3::new(100., 1., 0.));
    for dt in [0., f32::NAN, -1., 10., 1. / 60.] {
        c.step(&mut sk, dt);
        assert!(sk.world_pos(2).is_finite());
    }
}

#[test]
fn weighted_tangents_are_inverted_in_time() {
    use orbiters_character::physdata::{Curve, Key};
    let k = Key { time: 0., value: 0., out_slope: 0., in_slope: 0., weighted_mode: 3, in_weight: 0.5, out_weight: 0.25 };
    let c = Curve { keys: vec![k, Key { time: 1., value: 1., ..k }] };
    // At Bezier u=1/2, x controls [0, .25, .5, 1] yield x=13/32.
    assert!((c.eval(13. / 32.) - 0.5).abs() < 1e-6);
}

/// A stem that forks into two chains of two.
fn fork(multi: i32) -> (Skeleton, PhysBoneChain) {
    let sk = Skeleton::new(
        ["avatar", "stem", "fork", "a", "a tip", "b", "b tip"].map(String::from).to_vec(),
        vec![-1, 0, 1, 2, 3, 2, 5],
        vec![Vec3::ZERO, Vec3::ZERO, Vec3::Y, Vec3::new(-0.5, 0.5, 0.0), Vec3::Y, Vec3::new(0.5, 0.5, 0.0), Vec3::Y],
        vec![Quat::IDENTITY; 7],
        vec![Vec3::ONE; 7],
    );
    let cfg = PhysBoneSettings { enabled: true, root: 1, version: 1, multi_child_type: multi, pull: 0.2, spring: 0.5, gravity: 0.6, ..Default::default() };
    let c = PhysBoneChain::new(cfg, Arc::new([]), &sk);
    (sk, c)
}

#[test]
fn a_chain_that_forks_stays_in_one_piece() {
    for multi in 0..3 {
        let (mut sk, mut c) = fork(multi);
        for i in 0..240 {
            sk.reset_pose();
            sk.local_pos[0].x = (i as f32 * 0.09).sin();
            sk.update_world();
            c.step(&mut sk, 1.0 / 60.0);
            for (b, long) in [(2, 1.0), (3, 0.5f32.sqrt()), (4, 1.0), (5, 0.5f32.sqrt()), (6, 1.0)] {
                let p = sk.parent(b).unwrap();
                assert!((sk.world_pos(b).distance(sk.world_pos(p)) - long).abs() < 1e-3, "{multi}: bone {b} at {i}");
            }
            // Both branches go with the stem: neither stays upright where it would have been without it.
            let stem = sk.world_rot[1].inverse() * sk.world_rot[2];
            if multi == 0 {
                assert!(stem.angle_between(Quat::IDENTITY) < 1e-3);
            }
        }
    }
}

#[test]
fn hinge_and_polar_limits_hold_and_colliders_keep_out() {
    use orbiters_character::physdata::ColliderSettings;
    let (sk, cfg) = rig();
    let pull = |cfg: &PhysBoneSettings, colliders: Vec<ColliderSettings>, to: Option<Vec3>| {
        let mut sk = sk.clone();
        let mut c = PhysBoneChain::new(cfg.clone(), colliders.into(), &sk);
        for _ in 0..90 {
            sk.reset_pose();
            sk.update_world();
            c.grab(to.map(|to| (1, to)));
            c.step(&mut sk, 1.0 / 60.0);
        }
        sk.world_pos(2)
    };
    // A hinge turns about x only, a polar limit about x and z.
    let hinge = PhysBoneSettings { limit_type: 2, max_angle_x: 45.0, ..cfg.clone() };
    let p = pull(&hinge, vec![], Some(Vec3::new(3.0, 1.0, 3.0)));
    assert!(p.x.abs() < 1e-3 && (p.z.atan2(p.y).to_degrees() - 45.0).abs() < 0.5, "{p}");
    let polar = PhysBoneSettings { limit_type: 3, max_angle_x: 45.0, max_angle_z: 20.0, ..cfg.clone() };
    let p = pull(&polar, vec![], Some(Vec3::new(9.0, 0.1, 0.0)));
    assert!((p.x.asin().to_degrees() - 20.0).abs() < 0.5, "{p}");
    // (A bone that is held goes where the hand is; one that is not stays out of the ball it would stand in.)
    let ball = ColliderSettings { enabled: true, radius: 0.5, position: Vec3::new(0.2, 1.1, 0.0), rotation: Quat::IDENTITY, root: 0, ..Default::default() };
    let p = pull(&PhysBoneSettings { colliders: vec![0], ..cfg.clone() }, vec![ball.clone()], None);
    assert!(p.distance(ball.position) > 0.45, "{p}");
}

/// Its last bone ends in a point set by hand, 20 metres off: a hand has it where there is something of it.
#[test]
fn a_far_end_is_held_near() {
    let (mut sk, mut cfg) = rig();
    cfg.endpoint_position = Vec3::Y * 20.;
    let mut c = PhysBoneChain::new(cfg, Arc::new([]), &sk);
    let ends: Vec<_> = c.bones(&sk).map(|b| b.3.distance(b.2)).collect();
    assert_eq!(ends.len(), 2);
    assert!((ends[0] - 1.).abs() < 1e-5 && (ends[1] - 1.5).abs() < 1e-5, "{ends:?}");
    let to = sk.world_pos(2) + Vec3::new(1.2, 0.9, 0.);
    c.grab(Some((2, to)));
    for _ in 0..30 {
        sk.reset_pose();
        c.step(&mut sk, 1. / 60.);
    }
    let (_, _, from, end) = c.bones(&sk).last().unwrap();
    assert!(((end - from).normalize() - (to - from).normalize()).length() < 1e-3 && end.distance(to) < 0.01, "{end} is not at {to}");
}
