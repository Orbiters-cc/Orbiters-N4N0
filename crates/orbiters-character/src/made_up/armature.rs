//! The body that stands in where an avatar has no files here: a plain figure of smooth limbs and round joints, nobody's own and a little clear, with a
//! sentence printed on its chest that says so. It has every bone a person has, so that it moves as any avatar does.
use super::*;
use crate::format::Seen;

/// Which avatar it says it is: none there is.
pub const ID: &str = "avtr_00000000-0000-0000-0000-000000000001";

const LIMB: usize = 0;
const JOINT: usize = 1;
const EYE: usize = 2;
const SIGN: usize = 3;
const MIRRORED: usize = 4;

/// How wide the sign is along the chest, in hip heights: what that has room for; and how far it lies over it.
const WIDE: f32 = 0.262;
const OVER: f32 = 0.0022;
/// Its picture's height by its width.
pub const SIGN_SHAPE: f32 = 0.74;
/// How much of what is behind it shows through the body. (The words on it are whole.)
const CLEAR: f32 = 0.28;

pub fn is(c: &Character) -> bool {
    c.avatar_id == ID
}

fn materials() -> Vec<Material> {
    let plain = |name: &str, color: [f32; 3], smoothness| Material {
        name: name.into(),
        color: [color[0], color[1], color[2], 1.0],
        smoothness,
        clear: CLEAR,
        ..Material::default()
    };
    let sign = |name: &str, seen| Material { name: name.into(), picture: Some(0), alpha: Alpha::Blend, shading: Shading::Unlit, seen, ..Material::default() };
    vec![
        plain("Limb", [0.80, 0.82, 0.84], 0.35),
        plain("Joint", [0.27, 0.30, 0.34], 0.45),
        Material { shading: Shading::Flat, ..plain("Eye", [0.16, 0.18, 0.21], 0.6) },
        sign("Sign", Seen::Plainly),
        sign("Sign in a mirror", Seen::Mirrored),
    ]
}

/// `sign`: the picture of the sentence, clear but for its letters, [`SIGN_SHAPE`] as high as it is wide.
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
    let before = m.by[LIMB].len();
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
    let breast = m.by[LIMB][before..].to_vec();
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

    // The sign follows the chest, as far along it as it is wide: printed on it. Twice in one place: as it is read, and for a mirror, which turns it
    // round, the other way about.
    let (columns, rows, middle) = (32, 16, 1.32);
    let ahead: Vec<[Vec3; 3]> = breast.chunks_exact(3).map(|t| [0, 1, 2].map(|k| m.mesh.positions[t[k] as usize])).collect();
    let front = |x: f32, y: f32| ahead.iter().filter_map(|t| onto(t, x, y)).fold(0.0, f32::max);
    // How far to its side a corner is that lies so far along it.
    let mut along = vec![Vec2::ZERO];
    while let Some(last) = along.last().copied().filter(|a| a.y < WIDE / 2.0) {
        let x = last.x + 0.001;
        along.push(vec2(x, last.y + vec2(0.001, front(x, middle) - front(last.x, middle)).length()));
    }
    let side =
        |far: f32| along.windows(2).find(|a| a[1].y >= far.abs()).map_or(0.0, |a| a[0].x + 0.001 * (far.abs() - a[0].y) / (a[1].y - a[0].y)) * far.signum();
    let places: Vec<(Vec3, Vec2)> = (0..=rows)
        .flat_map(|row| (0..=columns).map(move |i| vec2(i as f32 / columns as f32, row as f32 / rows as f32)))
        .map(|uv| {
            let (x, y) = (side((0.5 - uv.x) * WIDE), middle + (uv.y - 0.5) * WIDE * SIGN_SHAPE);
            let lean = |a: f32, b: f32| (a - b) / 0.004;
            let out = vec3(lean(front(x - 0.002, y), front(x + 0.002, y)), lean(front(x, y - 0.002), front(x, y + 0.002)), 1.0).normalize();
            (vec3(x, y, front(x, y)) + out * OVER, uv)
        })
        .collect();
    for (material, turned) in [(SIGN, false), (MIRRORED, true)] {
        let first = m.mesh.positions.len() as u32;
        for (p, uv) in &places {
            m.corner(*p, vec2(if turned { 1.0 - uv.x } else { uv.x }, uv.y), one(chest));
            let n = m.mesh.normals.len() - 1;
            m.mesh.normals[n] = Vec3::Z;
        }
        for row in 0..rows as u32 {
            for i in 0..columns as u32 {
                let a = first + row * (columns as u32 + 1) + i;
                let b = a + columns as u32 + 1;
                // (It runs against the X axis: outward is ahead.)
                m.by[material].extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
    }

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

/// How far ahead this triangle is there; none beside it.
fn onto([a, b, c]: &[Vec3; 3], x: f32, y: f32) -> Option<f32> {
    let (p, q, r) = ((*b - *a).truncate(), (*c - *a).truncate(), vec2(x, y) - a.truncate());
    let all = p.perp_dot(q);
    let (s, t) = (r.perp_dot(q) / all, p.perp_dot(r) / all);
    (all.abs() > 1e-12 && s >= -1e-5 && t >= -1e-5 && s + t <= 1.0 + 1e-5).then(|| a.z + s * (b.z - a.z) + t * (c.z - a.z))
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
        let (mesh, tall) = (&c.meshes[0], Build::HUMAN.tall);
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
        // It lies on the chest all over, as near as something printed, and nothing of that comes through: at its corners and between them.
        let limbs = mesh.submeshes.iter().find(|s| s.material == LIMB).unwrap();
        let chest: Vec<[Vec3; 3]> = mesh.indices[limbs.first as usize..(limbs.first + limbs.count) as usize]
            .chunks_exact(3)
            .map(|t| [0, 1, 2].map(|k| mesh.positions[t[k] as usize] / tall))
            .filter(|t| t.iter().all(|p| p.z > 0.0 && p.x.abs() < 0.2 && (1.15..1.5).contains(&p.y)))
            .collect();
        let (mut near, mut far) = (f32::MAX, 0.0f32);
        for t in sign.chunks_exact(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.positions[i as usize] / tall);
            for p in [a, b, c, (a + b) / 2.0, (b + c) / 2.0, (c + a) / 2.0, (a + b + c) / 3.0] {
                let over = p.z - chest.iter().filter_map(|t| onto(t, p.x, p.y)).fold(0.0, f32::max);
                (near, far) = (near.min(over), far.max(over));
            }
        }
        assert!(near > 0.0008 && far < 0.007, "{near} to {far}");
        // Its middle is right ahead, its sides go round with the chest.
        let deep = sign.iter().map(|i| mesh.positions[*i as usize].z / tall);
        assert!(deep.clone().fold(0.0, f32::max) - deep.fold(1.0, f32::min) > 0.02);
        assert!(c.materials[SIGN].clear == 0.0 && c.materials[LIMB].clear > 0.2 && c.materials[JOINT].clear == c.materials[LIMB].clear);
    }
}
