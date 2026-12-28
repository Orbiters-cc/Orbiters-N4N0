//! The mouse near its face: after a moment it cannot be ignored, and right between the eyes it is looked at with both of them.
use crate::anim::smooth;
use glam::Vec2;

/// The mouse has to stay near the face for this long before it is looked at plainly.
const AFTER: f32 = 1.5;
/// Lying still there, it is dull after this long.
const DULL: f32 = 12.0;
/// And this long between the eyes: passing over them is nothing.
const SETTLES: f32 = 0.22;

/// The face as it is seen: the middle between the eyes, how far apart they are, and half of the head's width. In one unit.
#[derive(Clone, Copy, Debug)]
pub struct Face {
    pub at: Vec2,
    pub eyes: f32,
    pub half: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Notice {
    near: f32,
    between: f32,
    still: f32,
    stare: f32,
    cross: f32,
}

impl Notice {
    /// Goes on by `dt` seconds with the mouse there (none: it is elsewhere). `moved`: it is not where it was.
    pub fn step(&mut self, face: Face, mouse: Option<Vec2>, moved: bool, dt: f32) {
        let off = mouse.map(|m| m - face.at);
        // (What counts already counts a little farther: the head moves too.)
        let looks = self.near >= AFTER;
        let near = off.is_some_and(|o| o.length() < face.half * if looks { 3.1 } else { 2.5 });
        self.near = if near { (self.near + dt).min(AFTER) } else { (self.near - dt * 4.0).max(0.0) };
        self.still = if moved { 0.0 } else { self.still + dt };
        let (wide, high) = (face.eyes.max(face.half * 0.4) * 0.40, face.half * 0.34);
        let more = if self.cross > 0.5 { 1.5 } else { 1.0 };
        let on = off.is_some_and(|o| o.x.abs() < wide * more && o.y.abs() < high * more);
        self.between = if on { self.between + dt } else { 0.0 };
        let dull = self.still > DULL;
        let crossed = self.between > SETTLES && !dull;
        let stares = (near && self.near >= AFTER && !dull) || crossed;
        let toward = |x: &mut f32, on: bool, rate: f32| *x += (f32::from(on) - *x) * (1.0 - (-dt * rate).exp());
        toward(&mut self.stare, stares, if stares { 5.0 } else { 3.0 });
        toward(&mut self.cross, crossed, 9.0);
    }

    /// How plainly it is looked at, 0 to 1.
    pub fn stare(&self) -> f32 {
        smooth(self.stare)
    }
    /// How far the eyes are crossed over it, 0 to 1.
    pub fn cross(&self) -> f32 {
        smooth(self.cross)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FACE: Face = Face { at: Vec2::new(100.0, 100.0), eyes: 20.0, half: 30.0 };

    fn after(n: &mut Notice, at: Option<Vec2>, seconds: f32, moved: bool) -> (f32, f32) {
        (0..(seconds * 60.0).round() as u32).for_each(|_| n.step(FACE, at, moved, 1.0 / 60.0));
        (n.stare(), n.cross())
    }

    #[test]
    fn a_mouse_near_the_face_is_stared_at_after_a_while() {
        let beside = Some(Vec2::new(150.0, 95.0));
        let mut n = Notice::default();
        assert!(after(&mut n, beside, 1.4, true).0 < 0.01);
        let (stare, cross) = after(&mut n, beside, 0.9, true);
        assert!(stare > 0.9 && cross < 0.01, "{stare} {cross}");
        assert!(after(&mut n, None, 1.2, false).0 < 0.05);
        // Farther away, for as long as one likes: only glanced at, as ever.
        let mut n = Notice::default();
        assert!(after(&mut n, Some(Vec2::new(190.0, 100.0)), 5.0, true).0 < 0.01);
        // Left lying there it is dull in the end.
        let mut n = Notice::default();
        assert!(after(&mut n, beside, 6.0, false).0 > 0.9 && after(&mut n, beside, 9.0, false).0 < 0.05);
    }

    #[test]
    fn between_the_eyes_they_cross_and_passing_over_them_does_not() {
        let mid = Some(Vec2::new(102.0, 99.0));
        let mut n = Notice::default();
        assert!(after(&mut n, mid, 0.15, true).1 < 0.01);
        let (stare, cross) = after(&mut n, mid, 0.8, true);
        assert!(cross > 0.9 && stare > 0.7, "{stare} {cross}");
        // On one of the eyes it is not between them.
        assert!(after(&mut n, Some(Vec2::new(114.0, 99.0)), 0.7, true).1 < 0.1);
    }
}
