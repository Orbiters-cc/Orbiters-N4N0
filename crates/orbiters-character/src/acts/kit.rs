//! What several of them share, and everything they are written with.
pub use super::things::*;
pub use super::way::Way;
pub use super::{Act, Brings, Still};
pub use crate::anim::*;
pub use crate::ctx::Ctx;
pub use crate::frame::*;
pub use crate::fx::*;
pub use crate::pose::*;
pub use crate::props::*;
pub use crate::rig::Part;
pub use crate::touch::own::*;
pub use glam::{Quat, Vec3, Vec4, vec3, vec4};

pub fn you(ctx: &Ctx) -> Vec3 {
    ctx.you()
}
pub fn page(ctx: &Ctx) -> Vec3 {
    ctx.page()
}

/// Where it comes in from, beside its lane, behind the side menu.
pub const OUTSIDE: f32 = 1.33;

/// Small living drift of head and arms, on top of any held pose.
pub fn drift(p: &mut Pose, t: f32, period: f32, seed: u32, k: f32) {
    let n = noise3(t, period, 5, seed);
    let m = noise3(t, period, 3, seed + 7);
    p.head += j(n.x * 1.3, n.y * 1.6, n.z * 1.3) * k;
    p.neck += j(m.x * 0.6, m.y * 0.8, 0.0) * k;
    *p = p.torso(j(m.y * 0.5, m.z * 0.7, m.x * 0.4) * k);
    p.arm_l.fwd += m.x * 1.3 * k;
    p.arm_r.fwd += m.y * 1.3 * k;
    p.arm_l.fingers += fingers(0.05 * m.z * k);
    p.arm_r.fingers += fingers(0.05 * n.z * k);
}

/// A hand at `pos` with the elbow pointing toward `elbow` (own axes: x right, y up, z ahead). Works out the stage's
/// `elbow_out` for a trunk that stands about straight in `space`; `Root` counts as standing at neutral height. `pos` is on
/// the body the animations were composed on ([`Ctx::fit`]).
pub fn hand(ctx: &Ctx, k: usize, space: Space, pos: Vec3, fingers: Vec3, palm: Vec3, elbow: Vec3) -> Hand {
    hand_at(ctx, k, space, ctx.fit(space, pos), fingers, palm, elbow)
}

/// The same, at a place on this body.
pub fn hand_at(ctx: &Ctx, k: usize, space: Space, pos: Vec3, fingers: Vec3, palm: Vec3, elbow: Vec3) -> Hand {
    let s = if k == 0 { -1.0 } else { 1.0 };
    let up = match space {
        Space::Stage | Space::Root => 0.0,
        Space::Hips => 1.0,
        Space::Chest => ctx.body.shoulders - ctx.body.shoulders_up,
        Space::Head => ctx.body.eyes - ctx.body.eyes_up,
    };
    let dir = (pos - vec3(s * ctx.body.shoulder_half, ctx.body.shoulders - up, -0.015)).normalize_or(-Vec3::Y);
    let flat = |v: Vec3| (v - dir * dir.dot(v)).normalize_or(-Vec3::Z);
    let (from, to) = (flat(vec3(s * 0.45, -0.9, -0.55)), flat(elbow));
    let turn = dir.dot(from.cross(to)).atan2(from.dot(to)).to_degrees();
    Hand { hold: 1.0, pos, turn: 0.9, fingers, palm, elbow_out: -s * turn }
}
/// A hand's (fingers, palm) some of the way from one to the other, turned the short way round: straight from one to the other they can
/// pass through nothing, and snap over.
pub fn turned_over(a: (Vec3, Vec3), b: (Vec3, Vec3), k: f32) -> (Vec3, Vec3) {
    let q = |(fingers, palm): (Vec3, Vec3)| crate::rig::onto(Vec3::Z, Vec3::Y, fingers, palm);
    let q = q(a).slerp(q(b), k);
    (q * Vec3::Z, q * Vec3::Y)
}
/// A hand on the hip of its side.
pub fn hand_on_hip(ctx: &Ctx, k: usize) -> Hand {
    let (s, b) = (if k == 0 { -1.0 } else { 1.0 }, ctx.body);
    // (A long arm has its elbow farther back, not farther out.)
    let back = 0.45 + 5.0 * (b.arm / 0.85 - 1.0).max(0.0);
    let h = hand(ctx, k, Space::Hips, vec3(s * 0.14, 0.075, 0.03), vec3(-s * 0.35, -0.45, 0.8), vec3(-s, -0.15, 0.1), vec3(s, 0.0, -back));
    Hand { pos: vec3(s * (b.waist_side.max(b.hip_side * 0.92) + 0.028), 0.075, 0.03), ..h }
}
impl Held for Hand {
    fn held(self, hold: f32) -> Self {
        Hand { hold, ..self }
    }
}
pub trait Held {
    fn held(self, hold: f32) -> Self;
}
