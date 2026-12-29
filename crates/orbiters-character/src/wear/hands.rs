//! The hands on their controllers: where the wrist is, and what the fingers do.
use super::{HandInput, Pose};
use crate::pose::Fingers;
use glam::{Quat, Vec3};

/// SteamVR's own hand on a controller (`eBone_Wrist`, the right one; the left is it mirrored), for a controller that gives none.
const WRIST: Pose = Pose { at: Vec3::new(0.034_038, 0.036_503, 0.164_722), turn: Quat::from_xyzw(-0.078_608, 0.920_279, -0.379_296, -0.055_147) };

/// The wrist in the room (Unity's space, turned from the neutral hand's: fingers down, thumb ahead) of a controller there.
pub fn wrist(k: usize, controller: Pose, h: &HandInput) -> Pose {
    let on = h.wrist.filter(|p| p.at.is_finite() && p.turn.is_finite() && p.at.length() < 0.4 && p.turn.length_squared() > 0.5).unwrap_or_else(|| {
        let (p, q) = (WRIST.at, WRIST.turn);
        if k == 1 { WRIST } else { Pose { at: Vec3::new(-p.x, p.y, p.z), turn: Quat::from_xyzw(q.x, -q.y, -q.z, q.w) } }
    });
    let p = controller.of(Pose::new(on.at, on.turn.normalize()).flipped());
    // Its bone has the fingers along -Z (as flipped) and the thumb along +Y.
    let half = std::f32::consts::FRAC_1_SQRT_2;
    Pose::new(p.at, (p.turn * Quat::from_xyzw(0.0, half, half, 0.0)).normalize())
}

/// What the fingers are to do.
pub fn fingers(h: &HandInput) -> Fingers {
    if let Some([thumb, index, middle, ring, little]) = h.curls.map(|c| c.map(|c| if c.is_finite() { c.clamp(0.0, 1.0) } else { 0.0 })) {
        // Fingers that all are straight are spread a little.
        let open = 1.0 - (index + middle + ring + little) * 0.25;
        return Fingers { thumb: thumb * 0.85, index, middle, ring, little, spread: 0.45 * open - 0.1 };
    }
    let (t, g) = (h.trigger.clamp(0.0, 1.0), h.grip.clamp(0.0, 1.0));
    let on = |b: bool, k: f32| if b { k } else { 0.0 };
    // A finger that rests on the trigger is bent around it; one held off it points.
    let index = (on(h.trigger_touched || t > 0.02, 0.32) + 0.68 * t).min(1.0);
    let rest = 0.14 + 0.86 * g;
    let thumb = if h.thumb_touched { 0.55 + 0.25 * g } else { 0.1 - 0.4 * g };
    let open = (1.0 - g) * (1.0 - index);
    Fingers { thumb, index, middle: rest, ring: rest + 0.04 * (1.0 - g), little: rest + 0.06 * (1.0 - g), spread: 0.35 * open - 0.15 * g }
}

/// Goes toward `to`: fingers are quick, not instant.
pub fn follow(at: &mut Fingers, to: &Fingers, dt: f32) {
    let k = 1.0 - (-dt.max(0.0) / 0.045).exp();
    *at = *at + (*to - *at) * k;
}
