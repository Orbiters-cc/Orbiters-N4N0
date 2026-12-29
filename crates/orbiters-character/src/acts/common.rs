//! What several of these share: knees and mouth of whoever plays it, the small signs of a face.
use super::kit::*;
pub(super) use crate::thing::{Material, Mesh, MeshProp};

/// Its picture comes out of the dark behind the interface.
pub fn appears(f: &mut Frame, t: f32) {
    let k = smooth(t / 0.35);
    f.skin.opacity = k;
    f.props.iter_mut().for_each(|p| p.opacity *= k);
    f.meshes.iter_mut().for_each(|m| m.opacity *= k);
    f.fx.iter_mut().for_each(|x| x.fade(k));
    f.light.lamp_color *= k;
}

/// Where this one's mouth is, before the upper chest when it stands upright.
pub fn mouth(ctx: &Ctx) -> Vec3 {
    let b = &ctx.body;
    vec3(0.0, b.eyes - b.shoulders + b.shoulders_up - 0.43 * b.head_up, b.head_front)
}
/// The same from the head.
pub fn lips(ctx: &Ctx) -> Vec3 {
    let b = &ctx.body;
    vec3(0.0, b.eyes_up - 0.43 * b.head_up, b.head_front)
}

/// Where a knee is, stage space: the leg bent between its hip and its ankle, forward.
pub fn knee(ctx: &Ctx, f: &Frame, k: usize) -> Vec3 {
    let b = &ctx.body;
    let s = if k == 0 { -1.0 } else { 1.0 };
    let hip = f.root.point(f.pose.hips + vec3(s * b.hip_half, b.ankle + 0.985 * (b.thigh + b.shin), -0.02));
    let foot = &f.feet[k];
    let ankle = foot.pos + Vec3::Y * b.ankle;
    let way = ankle - hip;
    let far = way.length().clamp(0.05, 0.999 * (b.thigh + b.shin));
    let dir = way.normalize_or(-Vec3::Y);
    let along = (b.thigh * b.thigh - b.shin * b.shin + far * far) / (2.0 * far);
    let off = (b.thigh * b.thigh - along * along).max(0.0).sqrt();
    let ahead = Quat::from_rotation_y((foot.yaw + s * foot.knee_out).to_radians()) * Vec3::Z;
    hip + dir * along + (ahead - dir * dir.dot(ahead)).normalize_or(Vec3::Z) * off
}

/// Quick up, slow down, 0 before `at`.
pub fn hit(t: f32, at: f32, up: f32, down: f32) -> f32 {
    if t <= at { 0.0 } else { Ease::Out.over(t, at, at + up) * (1.0 - Ease::InOut.over(t, at + up, at + up + down)) }
}

/// A few small things flying off a place at a moment.
pub fn sparks(t: f32, start: f32, at: impl Into<Anchor>, dot: Dot, count: u32, color: Vec3, speed: f32) -> Fx {
    let c = color.extend(0.0);
    Fx::Emit(Emitter {
        now: t,
        at: at.into(),
        start,
        count,
        life: [0.4, 0.75],
        burst: [0.5 * speed, speed],
        pull: vec3(0.0, -0.9, 0.0),
        drag: 1.2,
        size: [0.02, 0.045, 0.02],
        color: [c + Vec4::W, c + Vec4::W * 0.9, c],
        dot,
        spin: 140.0,
        seed: 5,
        ..Emitter::default()
    })
}

// For what it does when it is touched.
/// A ring that opens and is gone, and a few stars: something met something.
pub fn smack(f: &mut Frame, t: f32, at: f32, place: Vec3, w: f32, seed: u32) {
    let x = span(t, at, at + 0.4);
    if x > 0.0 && x < 1.0 {
        f.fx.push(Fx::Sprite(Sprite { at: place.into(), size: 0.07 + 0.30 * Ease::Out.at(x), color: vec4(1.0, 0.9, 0.5, 0.75 * (1.0 - x) * w), add: 0.9, dot: Dot::Ring, ..Sprite::default() }));
    }
    let _ = seed;
    f.fx.push(sparks(t, at, place, Dot::Star, 7, vec3(1.0, 0.85, 0.35), 0.75).faded(w));
}
/// Laughing shoulders: `k` how much.
pub fn laughs(d: Does, t: f32, k: f32) -> Does {
    let ha = (t * 29.0).sin() * k;
    d.shrug(5.0 * k + 2.6 * ha).torso(j(3.0 * k + 1.6 * ha, 0.0, 0.0)).gaze(j(-7.0 * k + 1.5 * ha, 0.0, 0.0))
}
/// Shaken loosely from the wrist.
pub fn shaken(t: f32, a: f32, b: f32) -> f32 {
    (t * 34.0).sin() * window(t, a, b, 0.15)
}

// Things in its hands.
/// Turned on the lathe: rings of (radius, height, color) from the bottom up. `frill`: how far its rim waves, and how often.
pub fn lathe(rings: &[(f32, f32, Vec3)], frill: (f32, f32), stuff: Material) -> std::sync::Arc<Mesh> {
    const N: usize = 40;
    let mut m = Mesh::default();
    for (r, y, c) in rings {
        for i in 0..=N {
            let a = i as f32 / N as f32 * std::f32::consts::TAU;
            let r = r * (1.0 + frill.0 * (a * frill.1).cos());
            m.positions.push(vec3(a.sin() * r, *y, a.cos() * r));
            m.colors.push(c.extend(1.0));
        }
    }
    let w = N as u32 + 1;
    for k in 0..rings.len() as u32 - 1 {
        for i in 0..N as u32 {
            let a = k * w + i;
            m.indices.extend([a, a + 1, a + w, a + 1, a + w + 1, a + w]);
        }
    }
    m.materials.push(stuff);
    m.new()
}
/// Parts, and a mesh, measured from the upper chest.
pub fn at_chest(place: Place, parts: Vec<Prop>) -> Vec<Prop> {
    worn(place.put(parts), Part::UpperChest)
}
pub fn mesh_at_chest(place: Place, mesh: &std::sync::Arc<Mesh>) -> MeshProp {
    MeshProp::new(mesh, place.at, place.turn).worn(Part::UpperChest)
}
/// The same on its feet, without how the trunk leans.
pub fn from_chest(ctx: &Ctx, root: &Root, hips: Vec3, p: Vec3) -> Vec3 {
    root.point(p + hips + Vec3::Y * (ctx.body.shoulders - ctx.body.shoulders_up))
}
pub fn sprite(on: Anchor, size: f32, color: Vec4, dot: Dot) -> Sprite {
    Sprite { at: on, size, color, add: 0.8, dot, ..Sprite::default() }
}
/// From one hold to another without the elbow going round the long way.
pub fn over_to(a: Hand, mut b: Hand, k: f32) -> Hand {
    b.elbow_out -= 360.0 * ((b.elbow_out - a.elbow_out) / 360.0).round();
    a.mix(b, k)
}
/// One foot set over from one place to another between two moments: it peels off, goes over, and lands before it stands still.
pub fn stepped(a: Foot, b: Foot, t: f32, from: f32, to: f32, lift: f32) -> Foot {
    let x = span(t, from, to);
    let mut f = a.mix(b, Ease::InOut.over(x, 0.14, 0.88));
    let up = (x * std::f32::consts::PI).sin();
    f.pos.y += lift * up;
    f.roll += 30.0 * up * (1.0 - x);
    f
}

// Hiccups.
/// One hiccup: the belly jerks, shoulders and head are thrown up, and it all falls back.
pub fn hic(p: Pose, t: f32, at: f32, k: f32) -> Pose {
    let (jerk, late) = (hit(t, at, 0.085, 0.30) * k, hit(t, at + 0.035, 0.10, 0.36) * k);
    let mut p = p.torso(j(-10.0 * jerk, 0.0, 2.0 * jerk));
    p.hips.y += 0.030 * jerk;
    p.spine.pitch += 9.0 * jerk;
    p = p.gaze(j(-17.0 * late, 0.0, 5.0 * late));
    for a in [&mut p.arm_l, &mut p.arm_r] {
        a.shrug += 19.0 * jerk;
        a.side += 13.0 * late;
        a.elbow += 16.0 * late;
        a.fingers += Fingers { spread: 0.4 * late, ..fingers(-0.15 * late) };
    }
    p.tail += Tail { lift: 22.0 * late, curl: 22.0 * late, ..Tail::default() };
    p
}
pub fn hopped(f: &mut Frame, t: f32, at: f32, k: f32) {
    let up = hit(t, at, 0.07, 0.24) * k;
    f.feet.iter_mut().for_each(|f| f.roll += 16.0 * up);
}
/// It leaves the mouth as a small bubble.
pub fn hic_bubble(ctx: &Ctx, t: f32, at: f32) -> Fx {
    Fx::Emit(Emitter {
        now: t,
        at: Anchor::On(Part::Head, lips(ctx) + Vec3::Z * 0.02),
        start: at + 0.03,
        count: 3,
        life: [0.9, 1.4],
        vel: vec3(0.05, 0.20, 0.12),
        random: 0.07,
        sway: 0.03,
        size: [0.018, 0.042, 0.05],
        vary: 0.5,
        color: [vec4(0.6, 0.85, 0.9, 0.7), vec4(0.6, 0.85, 0.9, 0.55), vec4(0.6, 0.85, 0.9, 0.0)],
        add: 0.6,
        dot: Dot::Bubble,
        seed: 1 + (at * 10.0) as u32,
        ..Emitter::default()
    })
}
