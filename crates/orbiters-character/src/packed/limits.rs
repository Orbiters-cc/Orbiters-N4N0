//! What a packed avatar may hold. Both sides keep to it: the one that packs refuses what the other would refuse, and the one that
//! unpacks looks at every count before it sets anything aside.
use super::model::Head;
use crate::format::{EyeLook, LAID, Material, Rim};
use crate::physdata::{ColliderSettings, Curve, PhysBoneSettings};
use anyhow::{Result, ensure};
use glam::{Quat, Vec3};

pub const LIST_BYTES: usize = 64 << 10;
/// One avatar, all of it.
pub const ALL_BYTES: u64 = 128 << 20;
pub const MODEL_BYTES: u32 = 48 << 20;
/// The model unpacked, before its numbers are floats again (about three times that).
pub const MODEL_RAW: u32 = 96 << 20;
pub const SMALL_BYTES: u32 = 24 << 20;
pub const SHARP_BYTES: u32 = 8 << 20;
/// Of the model: what is not a long list.
pub const HEAD_BYTES: usize = 4 << 20;
pub const PICTURES: usize = 512;
pub const NAME: usize = 256;
pub const BONES: usize = 4096;
pub const DEEP: usize = 256;
pub const MESHES: usize = 1024;
pub const MATERIALS: usize = 1024;
pub const CORNERS: u64 = 2_000_000;
pub const INDICES: u64 = 12_000_000;
pub const SHAPES: usize = 4096;
pub const ALL_SHAPES: usize = 65_536;
pub const OFFSETS: u64 = 4_000_000;
pub const SUBMESHES: usize = 16_384;
/// The engine's own: a corner names its bone with sixteen bits.
pub const SKIN_BONES: usize = u16::MAX as usize;
pub const PHYS_BONES: usize = 1024;
pub const COLLIDERS: usize = 1024;
pub const KEYS: usize = 256;
/// No place, size or colour is further from zero.
pub const FAR: f32 = 1e6;

fn near(x: f32) -> bool {
    x.abs() <= FAR
}
fn near3(v: Vec3) -> bool {
    v.to_array().into_iter().all(near)
}
fn turn(q: Quat) -> bool {
    q.is_finite() && q.length_squared() > 1e-6 && q.length_squared() < 1e6
}

/// Every count and number of a model's head: nothing of it has been used before this.
pub(super) fn check(h: &Head) -> Result<()> {
    let named = |n: &str| n.len() <= NAME;
    ensure!(named(&h.name) && named(&h.avatar_id), "a name too long");
    ensure!(!h.bones.is_empty() && h.bones.len() <= BONES, "bones");
    let mut deep = vec![0usize; h.bones.len()];
    for (i, b) in h.bones.iter().enumerate() {
        let parent = usize::try_from(b.parent).ok();
        ensure!(if i == 0 { b.parent == -1 } else { parent.is_some_and(|p| p < i) }, "bones out of order");
        deep[i] = parent.map_or(0, |p| deep[p] + 1);
        ensure!(deep[i] < DEEP, "bones too deep");
        ensure!(named(&b.name) && near3(b.pos) && near3(b.scale) && turn(b.rot), "a bone");
    }
    ensure!(h.humanoid.len() <= BONES && h.meshes.len() <= MESHES && h.materials.len() <= MATERIALS && h.pictures.len() <= PICTURES, "too much of it");
    let (mut corners, mut indices, mut offsets, mut shapes, mut submeshes, mut skin) = (0, 0, 0, 0, 0, 0);
    for m in &h.meshes {
        ensure!(named(&m.name) && m.shapes.len() <= SHAPES, "a mesh");
        ensure!((2..=3).contains(&m.place_bytes) && (2..=3).contains(&m.uv_bytes), "a mesh's numbers");
        ensure!(m.place.iter().chain(&m.uv).all(|s| near(s.lo) && near(s.hi) && s.lo <= s.hi), "a mesh too large");
        for s in &m.shapes {
            ensure!(named(&s.name) && near(s.weight) && near(s.place) && near(s.normal), "a shape");
            offsets += u64::from(s.offsets);
        }
        corners += u64::from(m.corners);
        indices += u64::from(m.indices);
        shapes += m.shapes.len();
        submeshes += m.submeshes.len();
        skin += m.skin_bones.len();
    }
    ensure!(corners <= CORNERS && indices <= INDICES && offsets <= OFFSETS, "too many corners");
    ensure!(shapes <= ALL_SHAPES && submeshes <= SUBMESHES && skin <= SKIN_BONES, "too many parts");
    ensure!(h.materials.iter().all(material), "a material");
    ensure!(h.phys_bones.len() <= PHYS_BONES && h.phys_bones.iter().all(phys_bone), "a PhysBone");
    ensure!(h.colliders.len() <= COLLIDERS && h.colliders.iter().all(collider), "a collider");
    ensure!(near3(h.view_position) && h.visemes.len() <= 64 && h.eye_look.as_ref().is_none_or(eye_look), "a face");
    Ok(())
}

// Taken apart by name: a field added later does not come through unseen.

fn material(m: &Material) -> bool {
    let Material {
        name,
        color,
        picture: _,
        tiling,
        offset,
        alpha: _,
        cutoff,
        cull: _,
        shading: _,
        metallic,
        smoothness,
        surface_picture: _,
        normal_picture: _,
        normal_scale,
        emission,
        emission_picture: _,
        shade,
        shade_border,
        shade_blur,
        seen: _,
        clear: _,
        rims,
    } = m;
    let all = [&color[..], tiling, offset, emission, shade, &[*cutoff, *metallic, *smoothness, *normal_scale, *shade_border, *shade_blur]];
    name.len() <= NAME && all.into_iter().flatten().all(|x| near(*x)) && rims.len() <= LAID && rims.iter().all(rim)
}

fn rim(r: &Rim) -> bool {
    let Rim { color, picture: _, blend: _, of_base, laid, glow, outward: _, power, begins, whole, smooth: _, light } = r;
    color.iter().chain(light).chain([of_base, laid, glow, power, begins, whole]).all(|x| near(*x))
}

fn curve(c: &Curve) -> bool {
    // (A slope without end is Unity's way to write a step.)
    c.keys.len() <= KEYS
        && c.keys.iter().all(|k| near(k.time) && near(k.value) && near(k.in_weight) && near(k.out_weight) && !k.in_slope.is_nan() && !k.out_slope.is_nan())
}

fn phys_bone(p: &PhysBoneSettings) -> bool {
    let PhysBoneSettings {
        object,
        enabled: _,
        version: _,
        integration_type: _,
        root: _,
        ignore,
        ignore_other_phys_bones: _,
        endpoint_position,
        multi_child_type: _,
        pull,
        pull_curve,
        spring,
        spring_curve,
        stiffness,
        stiffness_curve,
        gravity,
        gravity_curve,
        gravity_falloff,
        gravity_falloff_curve,
        immobile_type: _,
        immobile,
        immobile_curve,
        allow_collision: _,
        radius,
        radius_curve,
        colliders,
        limit_type: _,
        max_angle_x,
        max_angle_x_curve,
        max_angle_z,
        max_angle_z_curve,
        limit_rotation,
        limit_rotation_x_curve,
        limit_rotation_y_curve,
        limit_rotation_z_curve,
        allow_grabbing: _,
        allow_posing: _,
        snap_to_hand: _,
        grab_movement,
        max_stretch,
        max_stretch_curve,
        max_squish,
        max_squish_curve,
        stretch_motion,
        stretch_motion_curve,
        is_animated: _,
        reset_when_disabled: _,
        parameter,
    } = p;
    let numbers =
        [pull, spring, stiffness, gravity, gravity_falloff, immobile, radius, max_angle_x, max_angle_z, grab_movement, max_stretch, max_squish, stretch_motion];
    let curves = [
        pull_curve,
        spring_curve,
        stiffness_curve,
        gravity_curve,
        gravity_falloff_curve,
        immobile_curve,
        radius_curve,
        max_angle_x_curve,
        max_angle_z_curve,
        limit_rotation_x_curve,
        limit_rotation_y_curve,
        limit_rotation_z_curve,
        max_stretch_curve,
        max_squish_curve,
        stretch_motion_curve,
    ];
    object.len() <= NAME
        && parameter.len() <= NAME
        && ignore.len() <= BONES
        && colliders.len() <= COLLIDERS
        && near3(*endpoint_position)
        && near3(*limit_rotation)
        && numbers.into_iter().all(|x| near(*x))
        && curves.into_iter().all(curve)
}

fn collider(c: &ColliderSettings) -> bool {
    let ColliderSettings { object, enabled: _, shape_type: _, inside_bounds: _, radius, height, position, rotation, bones_as_spheres: _, root: _ } = c;
    object.len() <= NAME && near(*radius) && near(*height) && near3(*position) && rotation.is_finite()
}

fn eye_look(e: &EyeLook) -> bool {
    let EyeLook { left_eye: _, right_eye: _, straight, up, down, left, right } = e;
    [straight, up, down, left, right].into_iter().all(|(l, r)| l.is_finite() && r.is_finite())
}
