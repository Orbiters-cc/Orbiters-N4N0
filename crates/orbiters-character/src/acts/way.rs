//! The way in, on foot.
use super::kit::*;

/// Comes in along a bent way, looks where it goes, and turns to its mark over the last steps.
#[derive(Clone, Copy)]
pub struct Way {
    pub gait: Gait,
    pub start: f32,
    pub steps: u32,
    /// The left foot goes first.
    pub left: bool,
    pub from: Vec3,
    /// What the way bends toward.
    pub via: Vec3,
    pub to: Root,
    /// How long a step is, in heights of the hips: 0.6 and more to look like walking, not like stealing in.
    pub stride: f32,
    /// Where along the way it begins to turn to its mark.
    pub turns: f32,
}
impl Way {
    /// When it has come to its mark.
    pub fn end(&self) -> f32 {
        self.start + (self.steps as f32 - 0.1) * self.gait.step
    }
    /// How far along: it keeps its stride to the last step.
    pub fn path(&self, t: f32) -> Root {
        let k = along(t, self.start, self.steps, &self.gait);
        let to = self.to.pos;
        // As long as its steps are, whatever the drawing of it says.
        let at = |x: f32| self.from.lerp(self.via, x).lerp(self.via.lerp(to, x), x);
        let long = (0..8).map(|i| at(i as f32 / 8.0).distance(at((i + 1) as f32 / 8.0))).sum::<f32>();
        let grow = self.stride * (self.steps as f32 - 0.8) / long;
        let (pos, way) = bend(to + (self.from - to) * grow, to + (self.via - to) * grow, to, k);
        let off = self.to.yaw - way;
        let off = off - 360.0 * (off / 360.0).round();
        Root { pos, yaw: way + off * smooth((k - self.turns) / (1.0 - self.turns)), ..self.to }
    }
    pub fn walked(&self, ctx: &Ctx, t: f32, close: [Foot; 2]) -> Walked {
        walk(ctx, t, self.start, self.steps, self.left, &self.gait, close, |t| self.path(t))
    }
    /// In from behind the tabs to a mark, there at a moment: whole steps, and on its way before it is seen.
    pub fn there(to: Root, done: f32, gait: Gait, stride: f32) -> Self {
        const STEPS: u32 = 4;
        Self { gait, start: done - (STEPS as f32 - 0.1) * gait.step, steps: STEPS, left: false, from: vec3(1.25, 0.0, -1.35), via: vec3(0.10, 0.0, -1.05), to, stride, turns: 0.55 }
    }
}
