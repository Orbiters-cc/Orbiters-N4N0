//! What a step of the worn avatar costs, on the made-up avatars with a tail, ears and as many more bones and PhysBones as people's
//! avatars have. `cargo run --release -p orbiters-character --example wear_cost`.
#[path = "../tests/people/mod.rs"]
mod people;
use orbiters_character::glam::{Quat, Vec3};
use orbiters_character::made_up::{Build, character};
use orbiters_character::physbone::PhysBoneChain;
use orbiters_character::rig::Rig;
use orbiters_character::wear::{How, Input, Role, Wearer};
use people::*;
use std::sync::Arc;
use std::time::Instant;

fn main() {
    let roles = [Role::Waist, Role::FootL, Role::FootR, Role::Chest, Role::KneeL, Role::KneeR, Role::ElbowL, Role::ElbowR];
    for (name, more, trackers, system) in [("plain, 3 points", 0, 0, 1), ("plain, 11 points", 0, 8, 1), ("another space, 11 points", 0, 8, 2), ("300 more bones on 30 PhysBones, 11 points", 30, 8, 2)] {
        let mut c = character(Build::DIGITIGRADE);
        let head = c.skeleton.find("Head").unwrap();
        for k in 0..more {
            let mut under = head;
            for i in 0..10 {
                let s = &mut c.skeleton;
                s.names.push(format!("Strand{k}_{i}"));
                s.parents.push(under as i32);
                for (v, x) in [(&mut s.rest_pos, Vec3::new(0.01, -0.03, -0.01)), (&mut s.local_pos, Vec3::new(0.01, -0.03, -0.01))] {
                    v.push(x);
                }
                (s.rest_rot.push(Quat::IDENTITY), s.local_rot.push(Quat::IDENTITY));
                (s.rest_scale.push(Vec3::ONE), s.local_scale.push(Vec3::ONE));
                (s.world.push(Default::default()), s.world_rot.push(Quat::IDENTITY));
                under = s.names.len() - 1;
                if i == 0 {
                    let mut p = c.phys_bones[0].clone();
                    (p.root, p.object) = (under, "Strand".into());
                    c.phys_bones.push(p);
                }
            }
        }
        let (rig, skel) = Rig::new(&c).unwrap();
        let model = orbiters_character::mesh::Model::new(&c, &skel, &rig.faces, rig.floor).unwrap();
        let chains: Vec<_> = c.phys_bones.iter().map(|p| PhysBoneChain::new(p.clone(), Arc::from(vec![]), &skel)).collect();
        let bones = skel.len();
        let mut w = Wearer::new(Arc::new(rig), skel, chains, model.binds, How { height: Some(1.75), ..How::default() });
        let mut p = Person::new(Build::HUMAN, 1.75);
        for (i, r) in roles.into_iter().take(trackers).enumerate() {
            let space = if system == 1 { (0.0, Vec3::ZERO) } else { (1.0, Vec3::new(1.0, 0.5, 0.0)) };
            p.wear(10 + i as u32, r, Quat::from_rotation_x(i as f32), system, space);
        }
        let mut took = vec![];
        let mut out = vec![];
        for i in 0..4000 {
            let t = i as f32 / 90.0;
            let mut f = p.frame();
            f.pose = orbiters_character::anim::stand::relaxed();
            f.root.pos = Vec3::new((t * 0.5).sin() * 0.8, 0.0, (t * 0.3).sin() * 0.8);
            f.root.yaw = (t * 0.4).sin() * 90.0;
            f.feet = p.ctx.stand(&f.root);
            p.pose(&f);
            let seen = p.seen();
            let began = Instant::now();
            w.step(&Input { seen: &seen, hands: p.hands, dt: 1.0 / 90.0 });
            w.palette(false, &mut out);
            took.push(began.elapsed().as_secs_f32() * 1e3);
        }
        took.sort_by(f32::total_cmp);
        let mean = took.iter().sum::<f32>() / took.len() as f32;
        println!("{name}: {bones} bones, mean {mean:.4} ms, median {:.4}, 99 % {:.4}, most {:.4}", took[2000], took[3960], took[3999]);
    }
}
