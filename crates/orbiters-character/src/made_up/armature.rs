//! The body that stands in where an avatar has no files here: a plain figure of smooth limbs and round joints, nobody's own, with a sentence on its
//! chest that says so. It has every bone a person has, so that it moves as any avatar does.
use super::*;
use crate::format::Seen;

/// Which avatar it says it is: none there is.
pub const ID: &str = "avtr_00000000-0000-0000-0000-000000000001";

const LIMB: usize = 0;
const JOINT: usize = 1;
const EYE: usize = 2;
const SIGN: usize = 3;
const MIRRORED: usize = 4;

/// How wide the sign is, and how high at most, in hip heights: what a chest has room for.
const WIDE: f32 = 0.285;
/// Its picture's height by its width.
pub const SIGN_SHAPE: f32 = 0.72;

pub fn is(c: &Character) -> bool {
    c.avatar_id == ID
}

fn materials() -> Vec<Material> {
    let plain =
        |name: &str, color: [f32; 3], smoothness| Material { name: name.into(), color: [color[0], color[1], color[2], 1.0], smoothness, ..Material::default() };
    let sign = |name: &str, seen| Material { name: name.into(), picture: Some(0), alpha: Alpha::Cutout, shading: Shading::Flat, seen, ..Material::default() };
    vec![
        plain("Limb", [0.80, 0.82, 0.84], 0.35),
        plain("Joint", [0.27, 0.30, 0.34], 0.45),
        Material { shading: Shading::Flat, ..plain("Eye", [0.16, 0.18, 0.21], 0.6) },
        sign("Sign", Seen::Plainly),
        sign("Sign in a mirror", Seen::Mirrored),
    ]
}

/// `sign`: the picture of the sentence, [`SIGN_SHAPE`] as high as it is wide.
pub fn armature(sign: Picture) -> Character {
    use HumanBone as H;
    let mut c = character(Build { arms_down: 0.55, ..Build::HUMAN });
    let tall = Build::HUMAN.tall;
    let place = |h: H| c.humanoid.iter().find(|b| b.0 == h).map(|b| (b.1, c.skeleton.world[b.1].w_axis.truncate() / tall));
    let at = |h: H| place(h).unwrap_or((0, Vec3::ZERO));
    let mut m = Maker {
        names: vec![],
        parents: vec![],
        at: vec![],
        turn: vec![],
        human: vec![],
        mesh: Mesh { name: "Stand-in".into(), ..Mesh::default() },
        by: vec![vec![]; 5],
    };
    let f = 2;
    let one = |b: usize| (b, b, 0.0);
    let ball = |m: &mut Maker, h: H, r: f32| {
        let (b, p) = at(h);
        m.ball(JOINT, p, Vec3::splat(r), b, f);
    };

    // The trunk: hips, a waist that bends, a chest.
    let ((hips, _), (spine, _), (chest, _), (neck, neck_at), (head, head_at)) = (at(H::Hips), at(H::Spine), at(H::Chest), at(H::Neck), at(H::Head));
    m.loft(
        JOINT,
        Vec3::X,
        20 * f,
        &[
            (vec3(0.0, 0.99, 0.0), vec2(0.105, 0.072), one(hips)),
            (vec3(0.0, 1.05, 0.0), vec2(0.100, 0.070), (hips, spine, 0.4)),
            (vec3(0.0, 1.11, 0.0), vec2(0.098, 0.070), one(spine)),
            (vec3(0.0, 1.17, 0.0), vec2(0.104, 0.074), (spine, chest, 0.6)),
            (vec3(0.0, 1.22, 0.0), vec2(0.106, 0.076), one(chest)),
        ],
    );
    m.loft(
        LIMB,
        Vec3::X,
        20 * f,
        &[
            (vec3(0.0, 0.895, 0.0), vec2(0.045, 0.045), one(hips)),
            (vec3(0.0, 0.915, 0.0), vec2(0.110, 0.080), one(hips)),
            (vec3(0.0, 0.955, 0.0), vec2(0.150, 0.098), one(hips)),
            (vec3(0.0, 1.000, 0.0), vec2(0.150, 0.098), one(hips)),
            (vec3(0.0, 1.035, 0.0), vec2(0.128, 0.086), one(hips)),
            (vec3(0.0, 1.045, 0.0), vec2(0.100, 0.066), one(hips)),
        ],
    );
    m.loft(
        LIMB,
        Vec3::X,
        24 * f,
        &[
            (vec3(0.0, 1.165, 0.0), vec2(0.100, 0.070), one(chest)),
            (vec3(0.0, 1.175, 0.002), vec2(0.128, 0.088), one(chest)),
            (vec3(0.0, 1.215, 0.004), vec2(0.146, 0.100), one(chest)),
            (vec3(0.0, 1.320, 0.006), vec2(0.162, 0.108), one(chest)),
            (vec3(0.0, 1.405, 0.002), vec2(0.158, 0.100), one(chest)),
            (vec3(0.0, 1.455, -0.004), vec2(0.128, 0.080), one(chest)),
            (vec3(0.0, 1.485, -0.010), vec2(0.070, 0.055), one(chest)),
            (vec3(0.0, 1.492, -0.012), vec2(0.040, 0.036), one(chest)),
        ],
    );
    m.loft(
        JOINT,
        Vec3::X,
        14 * f,
        &[
            (vec3(0.0, 1.475, -0.012), vec2(0.036, 0.036), one(chest)),
            (neck_at, vec2(0.035, 0.035), (chest, neck, 0.6)),
            (head_at, vec2(0.035, 0.036), (neck, head, 0.6)),
            (head_at + vec3(0.0, 0.03, 0.006), vec2(0.036, 0.038), one(head)),
        ],
    );

    // A smooth head with two eyes that look and blink.
    let k = 0.135;
    let on = |x: f32, y: f32, z: f32| head_at + vec3(x, y + 0.72, z + 0.12) * k;
    m.ball(LIMB, on(0.0, 0.02, -0.02), vec3(0.76, 1.02, 0.88) * k, head, 2 * f);
    for (eye, blink, s) in [(H::EyeL, "Blink_L", -1.0f32), (H::EyeR, "Blink_R", 1.0)] {
        let (bone, _) = at(eye);
        let p = on(s * 0.29, 0.02, 0.765);
        let of = m.ball(EYE, p, vec3(0.085, 0.135, 0.05) * k, bone, f);
        m.shape(blink, of, |v| Vec3::Y * (p.y - v.y) * 0.9);
    }

    // Limbs: a rigid piece from joint to joint, a ball in each.
    let limb = |m: &mut Maker, from: H, to: H, half: [f32; 2], gaps: [f32; 2]| {
        let ((b, a), (_, z)) = (at(from), at(to));
        let way = (z - a).normalize_or(Vec3::Y);
        m.limb(LIMB, &[(b, a + way * gaps[0], Vec2::splat(half[0]))], (z - way * gaps[1], Vec2::splat(half[1])), Vec3::X, f);
    };
    let fingers = |l: bool, i: u8, j: u8| if l { H::FingerL(i, j) } else { H::FingerR(i, j) };
    for (l, arm, leg) in [
        (true, [H::UpperArmL, H::LowerArmL, H::HandL], [H::UpperLegL, H::LowerLegL, H::FootL, H::ToesL]),
        (false, [H::UpperArmR, H::LowerArmR, H::HandR], [H::UpperLegR, H::LowerLegR, H::FootR, H::ToesR]),
    ] {
        for (h, r) in [(arm[0], 0.050), (arm[1], 0.037), (arm[2], 0.027), (leg[0], 0.070), (leg[1], 0.051), (leg[2], 0.038)] {
            ball(&mut m, h, r);
        }
        limb(&mut m, arm[0], arm[1], [0.047, 0.038], [0.045, 0.040]);
        limb(&mut m, arm[1], arm[2], [0.038, 0.028], [0.040, 0.034]);
        limb(&mut m, leg[0], leg[1], [0.076, 0.055], [0.055, 0.052]);
        limb(&mut m, leg[1], leg[2], [0.054, 0.036], [0.054, 0.045]);
        let ((hand, wrist), (_, knuckle)) = (at(arm[2]), at(fingers(l, 2, 0)));
        let way = (knuckle - wrist).normalize_or(Vec3::Y);
        m.limb(LIMB, &[(hand, wrist + way * 0.018, vec2(0.028, 0.020))], (knuckle - way * 0.004, vec2(0.040, 0.016)), Vec3::Z, f);
        for i in 0..5 {
            let joints: Vec<_> = (0..3).filter_map(|j| place(fingers(l, i, j))).map(|(b, p)| (b, p, Vec2::splat(0.0115))).collect();
            if let [.., (_, a, _), (_, z, _)] = joints[..] {
                m.limb(LIMB, &joints, (z + (z - a) * 0.85, Vec2::splat(0.009)), Vec3::Z, f);
            }
        }
        let ((foot, ankle), (toes, _)) = (at(leg[2]), at(leg[3]));
        let ring = |y: f32, z: f32, w: f32, h: f32, held: Held| (vec3(ankle.x, y, z), vec2(w, h), held);
        let sole = m.loft(
            LIMB,
            Vec3::X,
            14 * f,
            &[
                ring(0.045, -0.090, 0.018, 0.026, one(foot)),
                ring(0.048, -0.078, 0.038, 0.046, one(foot)),
                ring(0.050, -0.030, 0.043, 0.052, one(foot)),
                ring(0.040, 0.045, 0.047, 0.040, one(foot)),
                ring(0.033, 0.090, 0.049, 0.033, (foot, toes, 0.5)),
                ring(0.028, 0.145, 0.043, 0.027, one(toes)),
                ring(0.024, 0.172, 0.020, 0.015, one(toes)),
            ],
        );
        for p in &mut m.mesh.positions[sole] {
            p.y = p.y.max(0.0);
        }
    }

    // The sign lies on the chest, a little less round than it. Twice in one place: as it is read, and for a mirror, which turns it
    // round, the other way about.
    let (columns, middle) = (16, vec3(0.0, 1.325, 0.121));
    let mut plate = |material: usize, half: Vec2, back: f32, turned: bool| {
        let first = m.mesh.positions.len() as u32;
        for row in 0..2 {
            for i in 0..=columns {
                let t = i as f32 / columns as f32;
                let x = (0.5 - t) * 2.0 * half.x;
                let bend = 0.036 * (x / (WIDE / 2.0)).powi(2);
                let p = middle + vec3(x, (row as f32 - 0.5) * 2.0 * half.y, -bend - back);
                m.corner(p, vec2(if turned { 1.0 - t } else { t }, row as f32), one(chest));
                let n = m.mesh.normals.len() - 1;
                m.mesh.normals[n] = vec3(x * 0.072 / (WIDE / 2.0).powi(2), 0.0, 1.0).normalize();
            }
        }
        for i in 0..columns as u32 {
            let (a, b) = (first + i, first + i + columns as u32 + 1);
            // (It runs against the X axis: outward is ahead.)
            m.by[material].extend([a, b, a + 1, a + 1, b, b + 1]);
        }
    };
    let half = vec2(WIDE, WIDE * SIGN_SHAPE) / 2.0;
    plate(SIGN, half, 0.0, false);
    plate(MIRRORED, half, 0.0, true);

    let mut mesh = m.mesh;
    mesh.positions.iter_mut().for_each(|p| *p *= tall);
    mesh.shapes.iter_mut().flat_map(|s| &mut s.offsets).for_each(|o| o.1 *= tall);
    (mesh.skin_bones, mesh.bind_poses) = (c.meshes[0].skin_bones.clone(), c.meshes[0].bind_poses.clone());
    for (material, tris) in m.by.into_iter().enumerate().filter(|(_, t)| !t.is_empty()) {
        mesh.submeshes.push(Submesh { first: mesh.indices.len() as u32, count: tris.len() as u32, material });
        mesh.indices.extend(tris);
    }
    (c.name, c.avatar_id) = ("Stand-in".into(), ID.into());
    (c.meshes, c.materials, c.pictures) = (vec![mesh], materials(), vec![sign]);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank() -> Picture {
        Picture { width: 4, height: 3, linear: false, data: super::super::picture().data }
    }

    /// It has all a body needs, its sign faces ahead before its chest, and reads from its right to its left: to whoever stands before it, from left to
    /// right. The one for a mirror lies in the same place the other way about.
    #[test]
    fn it_stands_and_its_sign_reads_from_the_front() {
        let c = armature(blank());
        c.check().unwrap();
        assert!(is(&c) && !is(&character(Build::HUMAN)));
        crate::rig::Rig::new(&c).unwrap();
        let mesh = &c.meshes[0];
        let of = |material: usize| {
            let s = mesh.submeshes.iter().find(|s| s.material == material).unwrap();
            mesh.indices[s.first as usize..(s.first + s.count) as usize].to_vec()
        };
        let (sign, mirrored) = (of(SIGN), of(MIRRORED));
        for (tris, runs) in [(&sign, -1.0), (&mirrored, 1.0)] {
            for t in tris.chunks_exact(3) {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.positions[i as usize]);
                assert!((b - a).cross(c - a).z > 0.0);
            }
            let across: f32 = tris.iter().map(|i| mesh.positions[*i as usize].x * (mesh.uvs[*i as usize].x - 0.5)).sum();
            assert!(across * runs > 0.0);
        }
        // Nothing of the chest comes through it.
        let front = |x: f32, y: f32| {
            let s = &mesh.submeshes.iter().find(|s| s.material == LIMB).unwrap();
            let near = |i: &&u32| (mesh.positions[**i as usize] - vec3(x, y, 0.0)).truncate().length() < 0.03;
            mesh.indices[s.first as usize..(s.first + s.count) as usize].iter().filter(near).map(|i| mesh.positions[*i as usize].z).fold(0.0, f32::max)
        };
        for i in &sign {
            let p = mesh.positions[*i as usize];
            assert!(p.z > front(p.x, p.y) - 0.012, "{p}: {}", front(p.x, p.y));
        }
    }
}
