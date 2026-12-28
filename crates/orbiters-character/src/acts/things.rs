//! Things that are held, carried and sat on: small rigid groups of parts, and the hands that go with them.
use super::kit::hand_at;
use crate::anim::{Ease, span};
use crate::ctx::Ctx;
use crate::frame::{Foot, Hand, Space};
use crate::props::{Prop, Solid};
use crate::rig::Part;
use glam::{EulerRot, Quat, Vec3, vec3};

/// Where a thing is and how it is turned, in whatever it is measured from.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub at: Vec3,
    pub turn: Quat,
}
/// `turn`: yaw, pitch, lean as everywhere on the stage.
pub fn place(at: Vec3, yaw: f32, pitch: f32, lean: f32) -> Place {
    Place { at, turn: Quat::from_rotation_y(yaw.to_radians()) * Quat::from_rotation_x(pitch.to_radians()) * Quat::from_rotation_z(-lean.to_radians()) }
}
impl Place {
    pub fn point(&self, p: Vec3) -> Vec3 {
        self.at + self.turn * p
    }
    /// The same turn at another place.
    pub fn moved_to(self, at: Vec3) -> Self {
        Self { at, ..self }
    }
    /// The way from one place to another.
    pub fn to(self, o: Self, k: f32) -> Self {
        Self { at: self.at.lerp(o.at, k), turn: self.turn.slerp(o.turn, k) }
    }
    /// The parts, built around the origin, put here.
    pub fn put(&self, parts: Vec<Prop>) -> Vec<Prop> {
        parts
            .into_iter()
            .map(|p| {
                let own =
                    Quat::from_rotation_y(p.turn.x.to_radians()) * Quat::from_rotation_x(p.turn.y.to_radians()) * Quat::from_rotation_z(-p.turn.z.to_radians());
                let (y, x, z) = (self.turn * own).to_euler(EulerRot::YXZ);
                Prop { pos: self.point(p.pos), turn: vec3(y.to_degrees(), x.to_degrees(), -z.to_degrees()), ..p }
            })
            .collect()
    }
    /// A hand on the thing: where, where its fingers point and its palm looks, all in the thing's own axes; the elbow in
    /// the body's. The thing is where it is on this body.
    pub fn grip(&self, ctx: &Ctx, k: usize, space: Space, at: Vec3, fingers: Vec3, palm: Vec3, elbow: Vec3) -> Hand {
        hand_at(ctx, k, space, self.point(at), self.turn * fingers, self.turn * palm, elbow)
    }
}
/// Along a list of moments; between two of them the way goes by `ease` of the later one.
pub fn places(t: f32, keys: &[(f32, Place, Ease)]) -> Place {
    let Some(first) = keys.first() else { return place(Vec3::ZERO, 0.0, 0.0, 0.0) };
    if t <= first.0 {
        return first.1;
    }
    for w in keys.windows(2) {
        if t < w[1].0 {
            return w[0].1.to(w[1].1, w[1].2.at(span(t, w[0].0, w[1].0)));
        }
    }
    keys[keys.len() - 1].1
}
pub fn worn(parts: Vec<Prop>, on: Part) -> Vec<Prop> {
    parts.into_iter().map(|p| p.worn(on)).collect()
}
pub fn faded(mut parts: Vec<Prop>, k: f32) -> Vec<Prop> {
    parts.iter_mut().for_each(|p| p.opacity *= k);
    parts
}
pub fn part(solid: Solid, at: Vec3, size: Vec3, color: Vec3) -> Prop {
    Prop::new(solid, at, size).color(color)
}
/// A foot taken from one place to another between `a` and `z`, lifted on the way.
pub fn step(t: f32, from: Foot, to: Foot, a: f32, z: f32, lift: f32) -> Foot {
    let x = span(t, a, z);
    let mut f = from.mix(to, Ease::InOut.at(x));
    let up = (x * std::f32::consts::PI).sin();
    f.pos.y += lift * up;
    f.roll += 240.0 * lift * up;
    f
}
