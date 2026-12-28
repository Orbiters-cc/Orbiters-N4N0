//! Simple things made of primitives: lit, shadowed, in stage space and hip heights.
use glam::{Mat4, Quat, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Solid {
    /// Edges slightly rounded by light.
    Box,
    /// Standing along y.
    Cylinder,
    /// A ring lying flat; its thickness is `bend` times its radius.
    Torus,
    Sphere,
}

#[derive(Clone, Copy, Debug)]
pub struct Prop {
    pub solid: Solid,
    /// Its middle.
    pub pos: Vec3,
    /// Yaw, pitch, lean, degrees, with the same signs as the body.
    pub turn: Vec3,
    /// Whole width, height, depth.
    pub size: Vec3,
    /// Of `Torus`: thickness, 0.05 to 0.5.
    pub bend: f32,
    pub color: Vec3,
    pub metal: f32,
    /// 0 mirror, 1 chalk.
    pub rough: f32,
    pub glow: Vec3,
    /// Below 1 it is glass.
    pub opacity: f32,
    /// Light lines on its surface every so many hip heights; 0 none.
    pub lines: f32,
    /// Worn: `pos` and `turn` are then measured from this part of the body, in the character's axes, and go with it.
    pub on: Option<crate::rig::Part>,
}
impl Default for Prop {
    fn default() -> Self {
        Self {
            solid: Solid::Box,
            pos: Vec3::ZERO,
            turn: Vec3::ZERO,
            size: Vec3::splat(0.3),
            bend: 0.12,
            color: Vec3::new(0.010, 0.012, 0.0135),
            metal: 0.0,
            rough: 0.6,
            glow: Vec3::ZERO,
            opacity: 1.0,
            lines: 0.0,
            on: None,
        }
    }
}

impl Prop {
    pub fn new(solid: Solid, pos: Vec3, size: Vec3) -> Self {
        Self { solid, pos, size, ..Default::default() }
    }
    pub fn color(mut self, c: Vec3) -> Self {
        self.color = c;
        self
    }
    pub fn turned(mut self, yaw: f32, pitch: f32, lean: f32) -> Self {
        self.turn = Vec3::new(yaw, pitch, lean);
        self
    }
    pub fn metal(mut self, metal: f32, rough: f32) -> Self {
        self.metal = metal;
        self.rough = rough;
        self
    }
    pub fn worn(mut self, on: crate::rig::Part) -> Self {
        self.on = Some(on);
        self
    }
    pub fn clear(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }
    pub fn glowing(mut self, g: Vec3) -> Self {
        self.glow = g;
        self
    }
    pub(crate) fn same(&self, o: &Self) -> bool {
        self.solid == o.solid && self.on == o.on && self.pos.abs_diff_eq(o.pos, 1e-3) && self.size.abs_diff_eq(o.size, 1e-3)
    }
    pub(crate) fn matrix(&self) -> Mat4 {
        let q = Quat::from_rotation_y(self.turn.x.to_radians())
            * Quat::from_rotation_x(self.turn.y.to_radians())
            * Quat::from_rotation_z(-self.turn.z.to_radians());
        Mat4::from_scale_rotation_translation(self.size, q, self.pos)
    }
}
