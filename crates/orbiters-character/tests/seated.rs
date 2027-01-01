//! Who sits has both legs beside each other, never one inside the other, however thick they are.
use orbiters_character::acts::{act, ACTS};
use orbiters_character::check::look;
use orbiters_character::format::{Character, HumanBone as H};
use orbiters_character::glam::{Mat4, Vec3};
use orbiters_character::made_up::{character, Build};
use orbiters_character::mesh::Model;
use orbiters_character::player::Player;
use orbiters_character::rig::Rig;
use std::sync::Arc;

fn player(c: &Character) -> Player {
    let (rig, skel) = Rig::new(c).unwrap();
    let model = Model::new(c, &skel, &rig.faces, rig.floor).unwrap();
    Player::new(c, Arc::new(rig), skel, model.binds, &ACTS[0])
}

/// How far the surface of a thigh reaches past the middle between the two, hip heights: the most of it, without the part that is one with
/// the trunk.
fn past_the_middle(c: &Character, p: &Player) -> f32 {
    let s = &p.skel;
    let bone = |h: H| s.world_pos(c.bone(h).unwrap());
    let (l, r) = (bone(H::UpperLegL), bone(H::UpperLegR));
    let (mid, across) = ((l + r) * 0.5, (r - l).normalize());
    let mut most = 0.0f32;
    for (thigh, shin, way) in [(H::UpperLegL, H::LowerLegL, 1.0f32), (H::UpperLegR, H::LowerLegR, -1.0)] {
        let (thigh, from, to) = (c.bone(thigh).unwrap(), bone(thigh), bone(shin));
        for m in &c.meshes {
            let skin: Vec<Mat4> = m.skin_bones.iter().zip(&m.bind_poses).map(|(&b, bind)| s.world[b] * *bind).collect();
            for (v, at) in m.positions.iter().enumerate() {
                let Some(k) = (0..4).find(|&k| m.weights[v][k] > 0.5 && m.skin_bones[m.joints[v][k] as usize] == thigh) else { continue };
                let at: Vec3 = skin[m.joints[v][k] as usize].transform_point3(*at);
                let t = (at - from).dot(to - from) / (to - from).length_squared();
                if (0.35..1.0).contains(&t) {
                    most = most.max((at - mid).dot(across) * way);
                }
            }
        }
    }
    most / p.rig.unit
}

/// How deep a finger is in the thigh beside it, hip heights: the most of it, from the side.
fn in_a_thigh(c: &Character, p: &Player) -> f32 {
    let s = &p.skel;
    let bone = |h: H| c.bone(h).map(|b| s.world_pos(b));
    let across = (bone(H::UpperLegR).unwrap() - bone(H::UpperLegL).unwrap()).normalize();
    let mut most = 0.0f32;
    for (thigh, shin, hand, way) in [(H::UpperLegL, H::LowerLegL, H::HandL, -1.0f32), (H::UpperLegR, H::LowerLegR, H::HandR, 1.0)] {
        let (at, from, to) = (c.bone(thigh).unwrap(), bone(thigh).unwrap(), bone(shin).unwrap());
        let long = (to - from).normalize();
        let skin = |m: &orbiters_character::format::Mesh, v: usize| {
            let k = (0..4).find(|&k| m.weights[v][k] > 0.5 && m.skin_bones[m.joints[v][k] as usize] == at)?;
            let j = m.joints[v][k] as usize;
            Some((s.world[at] * m.bind_poses[j]).transform_point3(m.positions[v]))
        };
        let skin: Vec<Vec3> = c.meshes.iter().flat_map(|m| (0..m.positions.len()).filter_map(move |v| skin(m, v))).collect();
        let finger = |f: u8, j: u8| if way < 0.0 { H::FingerL(f, j) } else { H::FingerR(f, j) };
        for q in (0..5).flat_map(|f| (0..3).map(move |j| (f, j))).filter_map(|(f, j)| bone(finger(f, j))).chain(bone(hand)) {
            // (The skin as far along the thigh and about as high.)
            let beside = skin.iter().filter(|v| ((**v - q).dot(long)).abs() < 0.03 && (v.y - q.y).abs() < 0.03).map(|v| (*v - q).dot(across) * way);
            most = most.max(beside.fold(0.0, f32::max));
        }
    }
    most / p.rig.unit
}

#[test]
fn thick_legs_sit_beside_each_other_and_thin_ones_stay_together() {
    let seat = act("window-seat").unwrap();
    let thick = Build { thighs: 1.55, apart: 0.07, ..Build::HUMAN };
    for (name, b) in [("human", Build::HUMAN), ("paws", Build::DIGITIGRADE), ("thick", thick), ("thick, paws", Build { digitigrade: true, tail: true, ..thick }), ("thicker", Build { thighs: 1.8, apart: 0.1, ..Build::HUMAN })] {
        let c = character(b);
        let mut p = player(&c);
        p.play(seat);
        let lap = p.ctx.lap(81.0);
        assert!(if b.thighs > 1.0 { (4.0..25.0).contains(&lap) } else { lap < 2.0 }, "{name}: {lap}");
        for t in [6.5, 9.0, 12.0, 17.5] {
            p.seek(t);
            let past = past_the_middle(&c, &p);
            // (Soft as they are, they press together a little.)
            assert!(past < 0.022, "{name} at {t}: a thigh reaches {past} into the other");
            let deep = in_a_thigh(&c, &p);
            assert!(deep < 0.012, "{name} at {t}: a hand is {deep} in a thigh");
        }
        let found: Vec<String> = look(&mut p, seat).into_iter().map(|f| format!("{name}: {} {:.3} at {:.2} s", f.what, f.worst, f.at)).collect();
        assert!(found.is_empty(), "{}", found.join("\n"));
    }
}
