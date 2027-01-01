//! Avatars made up in code, for tests and pictures: nobody's own. A mannequin with the bones, shapes, materials and
//! PhysBones real ones have, in the builds real ones come in.
use crate::format::*;
use crate::physdata::PhysBoneSettings;
use crate::skeleton::Skeleton;
use glam::{Mat4, Quat, Vec2, Vec3, vec2, vec3};

pub mod armature;

/// How it is built. Lengths in hip heights.
#[derive(Clone, Copy, Debug)]
pub struct Build {
    /// Metres from the sole to the hips.
    pub tall: f32,
    pub head: f32,
    pub arms: f32,
    pub shoulders: f32,
    pub girth: f32,
    /// How thick its thighs are.
    pub thighs: f32,
    /// How far beside its hips each knee is as it was made, and twice as far its foot, metres.
    pub apart: f32,
    /// Walks on its toes, with paws and a long middle foot.
    pub digitigrade: bool,
    pub tail: bool,
    /// How many bones that has, how long it is and how thick, 1 as a fox's.
    pub tail_bones: usize,
    pub tail_long: f32,
    pub tail_thick: f32,
    pub ears: bool,
    /// Arms at rest: 0 straight out, 1 hanging down.
    pub arms_down: f32,
    /// The scale of its root, its bones made that much smaller.
    pub scale: f32,
    pub chest: bool,
    pub fingers: bool,
    /// Bones turned any way, as most files have them.
    pub turned: bool,
    /// Without what the project says of its humanoid: names only.
    pub unmapped: bool,
    /// How finely its surface is cut.
    pub fine: usize,
}

impl Build {
    /// A plain person in shoes.
    pub const HUMAN: Self = Self {
        tall: 0.94,
        head: 1.0,
        arms: 1.0,
        shoulders: 1.0,
        girth: 1.0,
        thighs: 1.0,
        apart: 0.0,
        digitigrade: false,
        tail: false,
        tail_bones: 7,
        tail_long: 1.0,
        tail_thick: 1.0,
        ears: false,
        arms_down: 0.0,
        scale: 1.0,
        chest: true,
        fingers: true,
        turned: true,
        unmapped: false,
        fine: 1,
    };
    /// Small, with a big head and short arms.
    pub const SMALL: Self = Self { tall: 0.42, head: 2.1, arms: 0.8, shoulders: 0.95, girth: 1.25, ears: true, arms_down: 0.5, ..Self::HUMAN };
    pub const DIGITIGRADE: Self = Self { tall: 0.85, head: 1.15, digitigrade: true, tail: true, ears: true, arms_down: 0.45, ..Self::HUMAN };
    /// With a big soft tail on few bones: most of it is far from any of them.
    pub const FLUFFY: Self = Self { tail_bones: 4, tail_long: 1.4, tail_thick: 3.5, ..Self::DIGITIGRADE };
}

struct Maker {
    names: Vec<String>,
    parents: Vec<i32>,
    at: Vec<Vec3>,
    turn: Vec<Quat>,
    human: Vec<(HumanBone, usize)>,
    mesh: Mesh,
    /// Triangles by material.
    by: Vec<Vec<u32>>,
}

/// What holds a ring of corners: one bone, or two with the second's share.
type Held = (usize, usize, f32);

impl Maker {
    fn bone(&mut self, name: &str, parent: usize, at: Vec3, human: Option<HumanBone>) -> usize {
        let i = self.names.len();
        self.names.push(name.into());
        self.parents.push(if i == 0 { -1 } else { parent as i32 });
        self.at.push(at);
        // Any way at all, the same every time.
        let k = i as f32;
        self.turn.push(Quat::from_scaled_axis(vec3((k * 1.7).sin(), (k * 2.3).cos(), (k * 3.1).sin()) * 1.9));
        self.human.extend(human.map(|h| (h, i)));
        i
    }

    fn corner(&mut self, p: Vec3, uv: Vec2, (a, b, share): Held) -> u32 {
        let m = &mut self.mesh;
        m.positions.push(p);
        m.normals.push(Vec3::ZERO);
        m.uvs.push(uv);
        m.joints.push([a as u16, b as u16, 0, 0]);
        m.weights.push([1.0 - share, share, 0.0, 0.0]);
        m.positions.len() as u32 - 1
    }

    /// A skin over rings along a line: (middle, half width along `side`, half depth, who holds it). Closed at both ends.
    fn loft(&mut self, material: usize, side: Vec3, around: usize, rings: &[(Vec3, Vec2, Held)]) -> std::ops::Range<usize> {
        let first = self.mesh.positions.len();
        let n = rings.len();
        for (i, (at, half, held)) in rings.iter().enumerate() {
            let along = (rings[(i + 1).min(n - 1)].0 - rings[i.saturating_sub(1)].0).normalize_or(Vec3::Y);
            let x = (side - along * along.dot(side)).normalize_or(along.any_orthonormal_vector());
            let z = along.cross(x);
            for k in 0..=around {
                let a = k as f32 / around as f32 * std::f32::consts::TAU;
                self.corner(*at + x * a.cos() * half.x + z * a.sin() * half.y, vec2(k as f32 / around as f32 * 2.0, i as f32 / (n - 1) as f32), *held);
            }
        }
        let row = around + 1;
        let mut tris = vec![];
        for i in 0..n - 1 {
            for k in 0..around {
                let a = (first + i * row + k) as u32;
                let (b, c, d) = (a + 1, a + row as u32, a + row as u32 + 1);
                tris.extend([a, c, b, b, c, d]);
            }
        }
        for (i, flip) in [(0, false), (n - 1, true)] {
            let (at, _, held) = rings[i];
            let m = self.corner(at, vec2(0.5, i as f32), held);
            for k in 0..around as u32 {
                let a = (first + i * row) as u32 + k;
                tris.extend(if flip { [m, a + 1, a] } else { [m, a, a + 1] });
            }
        }
        // Outward, whichever way the line ran.
        let middle = rings.iter().map(|r| r.0).sum::<Vec3>() / n as f32;
        let at = |i: u32| self.mesh.positions[i as usize];
        let out: f32 = tris.chunks_exact(3).map(|t| (at(t[1]) - at(t[0])).cross(at(t[2]) - at(t[0])).dot(at(t[0]) - middle)).sum();
        if out < 0.0 {
            tris.chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
        }
        for t in tris.chunks_exact(3) {
            let face = (at(t[1]) - at(t[0])).cross(at(t[2]) - at(t[0]));
            for i in t {
                self.mesh.normals[*i as usize] += face;
            }
        }
        // The seam runs down the back unseen.
        for i in 0..n {
            let (a, b) = (first + i * row, first + i * row + around);
            let both = self.mesh.normals[a] + self.mesh.normals[b];
            (self.mesh.normals[a], self.mesh.normals[b]) = (both, both);
        }
        let end = self.mesh.positions.len();
        self.mesh.normals[first..end].iter_mut().for_each(|v| *v = v.normalize_or(Vec3::Y));
        self.by[material].extend(tris);
        first..end
    }

    fn ball(&mut self, material: usize, at: Vec3, half: Vec3, held: usize, fine: usize) -> std::ops::Range<usize> {
        let n = 10 * fine;
        let rings: Vec<_> = (0..=n)
            .map(|i| {
                let a = (i as f32 / n as f32 * 0.98 + 0.01) * std::f32::consts::PI;
                (at - Vec3::Y * a.cos() * half.y, vec2(half.x, half.z) * a.sin(), (held, held, 0.0))
            })
            .collect();
        self.loft(material, Vec3::X, 16 * fine, &rings)
    }

    /// A limb over joints with the width at each; between two of them its corners follow both bones.
    fn limb(&mut self, material: usize, joints: &[(usize, Vec3, Vec2)], end: (Vec3, Vec2), side: Vec3, fine: usize) {
        let mut rings: Vec<(Vec3, Vec2, Held)> = vec![];
        for (i, (bone, at, half)) in joints.iter().enumerate() {
            let (to, to_half) = joints.get(i + 1).map_or(end, |j| (j.1, j.2));
            let before = if i > 0 { joints[i - 1].0 } else { *bone };
            let next = joints.get(i + 1).map_or(*bone, |j| j.0);
            let steps = 6 * fine;
            for k in 0..steps {
                let t = k as f32 / steps as f32;
                let held = if t < 0.17 {
                    (*bone, before, 0.5 - 3.0 * t)
                } else if t > 0.83 {
                    (*bone, next, (t - 0.83) * 3.0)
                } else {
                    (*bone, *bone, 0.0)
                };
                rings.push((at.lerp(to, t), half.lerp(to_half, t), held));
            }
        }
        let last = joints[joints.len() - 1].0;
        rings.push((end.0, end.1, (last, last, 0.0)));
        // Round ends.
        let tip = (end.0 - joints[joints.len() - 1].1).normalize_or(Vec3::Y);
        let r = end.1.min_element();
        rings.push((end.0 + tip * r * 0.6, end.1 * 0.75, (last, last, 0.0)));
        rings.push((end.0 + tip * r * 0.9, end.1 * 0.35, (last, last, 0.0)));
        self.loft(material, side, 12 * fine, &rings);
    }

    fn shape(&mut self, name: &str, of: std::ops::Range<usize>, to: impl Fn(Vec3) -> Vec3) {
        let offsets = of.map(|v| (v as u32, to(self.mesh.positions[v]), Vec3::ZERO)).collect();
        self.mesh.shapes.push(Shape { name: name.into(), offsets, weight: 0.0 });
    }
}

const SKIN: usize = 0;
const SHIRT: usize = 1;
const TROUSERS: usize = 2;
const SHOES: usize = 3;
const HAIR: usize = 4;
const EYES: usize = 5;
const TRIM: usize = 6;
const GLASS: usize = 7;

/// The same one with each of its materials a mesh of its own: a body and what it wears.
pub fn dressed(mut c: Character) -> Character {
    let whole = std::mem::take(&mut c.meshes);
    for mesh in whole {
        for part in mesh.submeshes.clone() {
            let name = c.materials[part.material].name.clone();
            c.meshes.push(Mesh { name, submeshes: vec![part], ..mesh.clone() });
        }
    }
    c
}

fn materials() -> Vec<Material> {
    let m = |name: &str, color: [f32; 3], shading, smoothness| Material {
        name: name.into(),
        color: [color[0], color[1], color[2], 1.0],
        shading,
        smoothness,
        shade: [0.72, 0.62, 0.68],
        ..Material::default()
    };
    vec![
        m("Skin", [0.86, 0.68, 0.58], Shading::Toon, 0.2),
        Material { picture: Some(0), tiling: [1.0, 3.0], ..m("Shirt", [1.0; 3], Shading::Lit, 0.15) },
        m("Trousers", [0.20, 0.23, 0.31], Shading::Lit, 0.2),
        m("Shoes", [0.88, 0.88, 0.86], Shading::Lit, 0.55),
        m("Hair", [0.34, 0.22, 0.17], Shading::Toon, 0.5),
        m("Eyes", [0.09, 0.10, 0.14], Shading::Flat, 0.9),
        Material { emission: [0.05, 0.55, 0.30], ..m("Trim", [0.05, 0.12, 0.09], Shading::Lit, 0.6) },
        Material { alpha: Alpha::Blend, color: [0.55, 0.75, 0.95, 0.35], cull: Cull::Off, ..m("Glasses", [0.0; 3], Shading::Lit, 0.95) },
    ]
}

/// A knitted band, as a PNG.
fn picture() -> Picture {
    let (w, h) = (64u32, 64u32);
    let mut rows = vec![];
    for y in 0..h {
        for x in 0..w {
            let band = (24..34).contains(&y);
            let knit = if (x / 4 + y / 4) % 2 == 0 { 8i32 } else { -8 };
            let c: [i32; 3] = if band { [226, 214, 190] } else { [176, 74, 62] };
            rows.extend(c.map(|c| (c + knit).clamp(0, 255) as u8));
            rows.push(255);
        }
    }
    let mut data = vec![];
    let png = image::codecs::png::PngEncoder::new(&mut data);
    let _ = image::ImageEncoder::write_image(png, &rows, w, h, image::ExtendedColorType::Rgba8);
    Picture { width: w, height: h, linear: false, data }
}

pub fn character(b: Build) -> Character {
    use HumanBone as H;
    let mut m = Maker {
        names: vec![],
        parents: vec![],
        at: vec![],
        turn: vec![],
        human: vec![],
        mesh: Mesh { name: "Body".into(), ..Mesh::default() },
        by: vec![vec![]; 8],
    };
    let f = b.fine.max(1);
    let g = b.girth;
    let root = m.bone("Made up", 0, Vec3::ZERO, None);
    let armature = m.bone("Armature", root, Vec3::ZERO, None);
    let hips_at = vec3(0.0, 1.0, 0.0);
    let hips = m.bone("Hips", armature, hips_at, Some(H::Hips));
    let spine_at = vec3(0.0, 1.09, -0.005);
    let spine = m.bone("Spine", hips, spine_at, Some(H::Spine));
    let chest_at = vec3(0.0, 1.22, -0.012);
    let chest = if b.chest { m.bone("Chest", spine, chest_at, Some(H::Chest)) } else { spine };
    let neck_at = vec3(0.0, 1.52, -0.015);
    let neck = m.bone("Neck", chest, neck_at, Some(H::Neck));
    let head_at = neck_at + vec3(0.0, 0.055, 0.008);
    let head = m.bone("Head", neck, head_at, Some(H::Head));
    let one = |b: usize| (b, b, 0.0);
    // Trunk: trousers to the waist, a shirt above.
    let r = |x: f32, z: f32| vec2(x, z) * g;
    m.loft(
        TROUSERS,
        Vec3::X,
        20 * f,
        &[
            (vec3(0.0, 0.90, 0.0), r(0.06, 0.05), one(hips)),
            (vec3(0.0, 0.93, 0.0), r(0.15, 0.095), one(hips)),
            (hips_at, r(0.165, 0.105), one(hips)),
            (vec3(0.0, 1.06, 0.0), r(0.145, 0.095), (hips, spine, 0.4)),
            (vec3(0.0, 1.10, 0.0), r(0.128, 0.085), one(spine)),
        ],
    );
    let sh = b.shoulders;
    m.loft(
        SHIRT,
        Vec3::X,
        20 * f,
        &[
            (vec3(0.0, 1.06, 0.0), r(0.150, 0.098), (hips, spine, 0.4)),
            (vec3(0.0, 1.12, 0.0), r(0.140, 0.095), one(spine)),
            (vec3(0.0, 1.20, 0.0), r(0.142 * sh, 0.098), (spine, chest, 0.5)),
            (vec3(0.0, 1.32, 0.005), r(0.162 * sh, 0.110), one(chest)),
            (vec3(0.0, 1.41, 0.0), r(0.165 * sh, 0.100), one(chest)),
            (vec3(0.0, 1.47, -0.005), r(0.130 * sh, 0.080), one(chest)),
            (vec3(0.0, 1.505, -0.01), r(0.06, 0.055), (chest, neck, 0.4)),
        ],
    );
    m.loft(
        SKIN,
        Vec3::X,
        14 * f,
        &[
            (vec3(0.0, 1.48, -0.012), r(0.05, 0.048), one(neck)),
            (neck_at + Vec3::Y * 0.02, r(0.045, 0.045), one(neck)),
            (head_at + vec3(0.0, 0.03, 0.01), r(0.045, 0.048), one(head)),
        ],
    );

    // The head, grown from the neck up.
    let k = b.head * 0.135;
    let on = |x: f32, y: f32, z: f32| head_at + vec3(x, y + 0.72, z + 0.12) * k;
    m.ball(SKIN, on(0.0, 0.0, 0.0), vec3(0.74, 0.98, 0.86) * k, head, 2 * f);
    m.ball(HAIR, on(0.0, 0.20, -0.16), vec3(0.86, 0.95, 0.92) * k, head, 2 * f);
    m.ball(SKIN, on(0.0, -0.18, 0.86), vec3(0.09, 0.11, 0.12) * k, head, f);
    for (l, s) in [(true, -1.0f32), (false, 1.0)] {
        let at = on(s * 0.29, 0.02, 0.76);
        let eye = m.bone(if l { "Eye_L" } else { "Eye_R" }, head, at, Some(if l { H::EyeL } else { H::EyeR }));
        let of = m.ball(EYES, at, vec3(0.105, 0.155, 0.06) * k, eye, f);
        m.shape(if l { "Blink_L" } else { "Blink_R" }, of.clone(), |p| Vec3::Y * (at.y - p.y) * 0.88);
        m.shape(if l { "EyeWideLeft" } else { "EyeWideRight" }, of, |p| Vec3::Y * (p.y - at.y) * 0.25);
        let lens = on(s * 0.30, 0.02, 0.93);
        m.ball(GLASS, lens, vec3(0.24, 0.20, 0.02) * k, head, f);
        if b.ears {
            let base = on(s * 0.55, 0.75, -0.10);
            let tip = base + vec3(s * 0.25, 0.75, -0.05) * k;
            let ear = m.bone(if l { "Ear_L" } else { "Ear_R" }, head, base, None);
            let mid = m.bone(if l { "Ear2_L" } else { "Ear2_R" }, ear, base.lerp(tip, 0.5), None);
            m.bone(if l { "EarTip_L" } else { "EarTip_R" }, mid, tip, None);
            m.limb(
                HAIR,
                &[(ear, base - Vec3::Y * 0.2 * k, vec2(0.30, 0.16) * k), (mid, base.lerp(tip, 0.5), vec2(0.24, 0.12) * k)],
                (tip, vec2(0.05, 0.05) * k),
                Vec3::X,
                f,
            );
        }
    }
    let lips = on(0.0, -0.52, 0.76);
    let mouth = m.ball(EYES, lips, vec3(0.17, 0.022, 0.05) * k, head, f);
    m.shape("MouthOpen", mouth.clone(), |p| Vec3::Y * ((p.y - lips.y) * 6.0 - 0.05 * k));
    m.shape("Smile", mouth, |p| Vec3::Y * (((p.x - lips.x) / k).powi(2) * 2.4 * k));

    for (l, s) in [(true, -1.0f32), (false, 1.0)] {
        let pick = |a: H, b: H| Some(if l { a } else { b });
        let side = if l { "Left" } else { "Right" };
        // The arm, from straight out to hanging.
        let a = (b.arms_down * 78.0).to_radians();
        let out = vec3(s * a.cos(), -a.sin(), 0.0);
        let shoulder = m.bone(&format!("{side} shoulder"), chest, vec3(s * 0.04, 1.455, -0.01), pick(H::ShoulderL, H::ShoulderR));
        let p0 = vec3(s * 0.175 * sh * g.sqrt(), 1.44, -0.012);
        let p1 = p0 + out * 0.29 * b.arms + Vec3::Z * -0.006;
        let p2 = p1 + out * 0.265 * b.arms + Vec3::Z * 0.006;
        let upper = m.bone(&format!("{side} arm"), shoulder, p0, pick(H::UpperArmL, H::UpperArmR));
        let fore = m.bone(&format!("{side} elbow"), upper, p1, pick(H::LowerArmL, H::LowerArmR));
        let hand = m.bone(&format!("{side} wrist"), fore, p2, pick(H::HandL, H::HandR));
        let t = 0.045 * g.sqrt();
        m.limb(SHIRT, &[(upper, p0 - out * 0.03, vec2(t * 1.35, t * 1.35)), (fore, p1, vec2(t, t))], (p2 - out * 0.035, vec2(t * 0.86, t * 0.86)), Vec3::Y, f);
        m.ball(TRIM, p2 - out * 0.03, vec3(t, t, t) * 0.92, fore, f);
        // The palm looks down when the arm is out: the thumb's side is ahead.
        let palm = out * 0.085 * b.arms;
        m.limb(SKIN, &[(hand, p2 - out * 0.02, vec2(0.030, 0.022))], (p2 + palm, vec2(0.042, 0.018)), Vec3::Z, f);
        let flat = out.cross(Vec3::Z) * s;
        for (i, name) in ["Thumb", "Index", "Middle", "Ring", "Little"].into_iter().enumerate() {
            let (from, way, long) = if i == 0 {
                (p2 + out * 0.03 + Vec3::Z * 0.032, (out * 0.75 + Vec3::Z * 0.65 + flat * -0.1).normalize(), 0.024)
            } else {
                (p2 + palm + Vec3::Z * (0.047 - 0.0235 * i as f32), out, [0.0, 0.027, 0.030, 0.028, 0.022][i])
            };
            let mut at = from;
            let mut under = hand;
            let mut joints = vec![];
            for j in 0..3u8 {
                if b.fingers {
                    under = m.bone(
                        &format!("{name}{}_{}", j + 1, if l { "L" } else { "R" }),
                        under,
                        at,
                        Some(if l { H::FingerL(i as u8, j) } else { H::FingerR(i as u8, j) }),
                    );
                }
                joints.push((under, at, Vec2::splat(0.0115 - 0.001 * f32::from(j))));
                at += way * long;
            }
            m.limb(SKIN, &joints, (at, Vec2::splat(0.008)), Vec3::Z, f);
        }

        // The leg.
        let q0 = vec3(s * 0.095 * g, 0.955, 0.0);
        let thigh = m.bone(&format!("{side} leg"), hips, q0, pick(H::UpperLegL, H::UpperLegR));
        let wide = g.sqrt();
        if b.digitigrade {
            let (q1, q2, q3) = (vec3(q0.x + s * b.apart, 0.60, 0.10), vec3(q0.x + s * b.apart * 2.0, 0.24, -0.13), vec3(q0.x + s * b.apart * 2.0, 0.055, 0.0));
            let shin = m.bone(&format!("{side} knee"), thigh, q1, pick(H::LowerLegL, H::LowerLegR));
            let foot = m.bone(&format!("{side} ankle"), shin, q2, pick(H::FootL, H::FootR));
            let toes = m.bone(&format!("{side} toe"), foot, q3, pick(H::ToesL, H::ToesR));
            m.limb(
                TROUSERS,
                &[(thigh, q0 + Vec3::Y * 0.02, vec2(0.085, 0.10) * wide * b.thighs), (shin, q1, vec2(0.058, 0.062) * wide * b.thighs)],
                (q2, vec2(0.035, 0.04) * wide),
                Vec3::X,
                f,
            );
            m.limb(
                SKIN,
                &[(foot, q2, vec2(0.036, 0.04) * wide), (toes, q3, vec2(0.05, 0.046))],
                (q3 + vec3(0.0, -0.012, 0.11), vec2(0.055, 0.038)),
                Vec3::X,
                f,
            );
        } else {
            let (q1, q2, q3) = (vec3(q0.x + s * b.apart, 0.52, 0.012), vec3(q0.x + s * b.apart * 2.0, 0.085, -0.02), vec3(q0.x + s * b.apart * 2.0, 0.03, 0.085));
            let shin = m.bone(&format!("{side} knee"), thigh, q1, pick(H::LowerLegL, H::LowerLegR));
            let foot = m.bone(&format!("{side} ankle"), shin, q2, pick(H::FootL, H::FootR));
            let toes = m.bone(&format!("{side} toe"), foot, q3, pick(H::ToesL, H::ToesR));
            m.limb(
                TROUSERS,
                &[(thigh, q0 + Vec3::Y * 0.02, vec2(0.082, 0.09) * wide * b.thighs), (shin, q1, vec2(0.055, 0.058) * wide * b.thighs)],
                (q2 + Vec3::Y * 0.02, vec2(0.045, 0.05) * wide),
                Vec3::X,
                f,
            );
            // A shoe with a flat sole.
            let ring = |y: f32, z: f32, w: f32, h: f32, held: Held| (vec3(q2.x, y, z), vec2(w, h), held);
            let shoe = m.loft(
                SHOES,
                Vec3::X,
                14 * f,
                &[
                    ring(0.05, -0.095, 0.02, 0.03, one(foot)),
                    ring(0.055, -0.085, 0.045, 0.055, one(foot)),
                    ring(0.062, -0.03, 0.05, 0.066, one(foot)),
                    ring(0.045, 0.05, 0.055, 0.047, one(foot)),
                    ring(0.036, 0.09, 0.058, 0.038, (foot, toes, 0.5)),
                    ring(0.032, 0.15, 0.052, 0.033, one(toes)),
                    ring(0.028, 0.185, 0.025, 0.02, one(toes)),
                ],
            );
            m.limb(SHOES, &[(foot, vec3(q0.x, 0.06, -0.03), vec2(0.045, 0.05))], (vec3(q0.x, 0.115, -0.025), vec2(0.045, 0.05)), Vec3::X, f);
            for p in &mut m.mesh.positions[shoe] {
                p.y = p.y.max(0.0);
            }
        }
    }
    let mut phys_bones = vec![];
    if b.tail {
        let mut at = vec3(0.0, 0.985, -0.09);
        let mut under = hips;
        let mut joints = vec![];
        let n = b.tail_bones.max(1);
        let each = 7.0 / n as f32;
        for i in 0..n {
            let k = i as f32 * each;
            under = m.bone(&format!("Tail{}", i + 1), under, at, None);
            joints.push((under, at, Vec2::splat((0.045 + 0.03 * (k / 6.0 * 2.6).min(3.0).sin()) * b.tail_thick)));
            at += vec3(0.0, -0.06 + 0.02 * k, -0.13) * each * b.tail_long;
        }
        phys_bones.push(PhysBoneSettings {
            object: "Tail".into(),
            enabled: true,
            version: 1,
            root: joints[0].0,
            endpoint_position: vec3(0.0, 0.0, 0.0),
            pull: 0.2,
            spring: 0.3,
            gravity: 0.05,
            allow_grabbing: 1,
            allow_posing: 1,
            grab_movement: 0.8,
            max_stretch: 0.1,
            limit_type: 1,
            max_angle_x: 60.0,
            ..Default::default()
        });
        m.limb(HAIR, &joints, (at, Vec2::splat(0.02)), Vec3::X, f);
    }
    if b.ears {
        for (i, _) in m.names.iter().enumerate().filter(|(_, n)| n.starts_with("Ear_")) {
            phys_bones.push(PhysBoneSettings {
                object: "Ear".into(),
                enabled: true,
                version: 1,
                root: i,
                pull: 0.4,
                spring: 0.3,
                allow_grabbing: 1,
                grab_movement: 0.8,
                limit_type: 1,
                max_angle_x: 40.0,
                ..Default::default()
            });
        }
    }

    // From places in hip heights to local transforms in metres, whichever way each bone is turned.
    let size = b.tall / b.scale;
    let n = m.names.len();
    let turn = |i: usize| if b.turned && i > 0 { m.turn[i] } else { Quat::IDENTITY };
    let (mut pos, mut rot, mut scale) = (vec![], vec![], vec![Vec3::ONE; n]);
    for i in 0..n {
        let p = m.parents[i].max(0) as usize;
        pos.push(turn(p).inverse() * ((m.at[i] - m.at[p]) * size));
        rot.push(if i == 0 { Quat::IDENTITY } else { (turn(p).inverse() * turn(i)).normalize() });
    }
    scale[0] = Vec3::splat(b.scale);
    let skeleton = Skeleton::new(m.names, m.parents, pos, rot, scale);
    let mut mesh = m.mesh;
    mesh.positions.iter_mut().for_each(|p| *p *= b.tall);
    mesh.shapes.iter_mut().flat_map(|s| &mut s.offsets).for_each(|o| o.1 *= b.tall);
    mesh.skin_bones = (0..n).collect();
    mesh.bind_poses = (0..n).map(|i| skeleton.world[i].inverse() * Mat4::IDENTITY).collect();
    for (material, tris) in m.by.into_iter().enumerate().filter(|(_, t)| !t.is_empty()) {
        mesh.submeshes.push(Submesh { first: mesh.indices.len() as u32, count: tris.len() as u32, material });
        mesh.indices.extend(tris);
    }
    Character {
        name: "Made up".into(),
        avatar_id: "avtr_00000000-0000-0000-0000-000000000000".into(),
        skeleton,
        humanoid: if b.unmapped { vec![] } else { m.human },
        meshes: vec![mesh],
        materials: materials(),
        pictures: vec![picture()],
        phys_bones,
        view_position: on(0.0, 0.02, 0.9) * b.tall,
        ..Character::default()
    }
}
