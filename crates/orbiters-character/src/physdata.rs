//! What the scene says about its PhysBones: every field of `VRCPhysBone` and `VRCPhysBoneCollider`.
//! Names are the component's own, in snake case. Bones are indices in the `Skeleton`.
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub time: f32,
    pub value: f32,
    pub in_slope: f32,
    pub out_slope: f32,
    /// 0 none, 1 in, 2 out, 3 both.
    pub weighted_mode: i32,
    pub in_weight: f32,
    pub out_weight: f32,
}

/// Unity's `AnimationCurve`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub keys: Vec<Key>,
}

impl Curve {
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Unity's `Evaluate` (cubic Hermite between keys, held before the first and after the last). An empty curve has
    /// no say in a PhysBone: it reads as 1, the factor that changes nothing.
    pub fn eval(&self, t: f32) -> f32 {
        let k = &self.keys;
        let (Some(first), Some(last)) = (k.first(), k.last()) else { return 1.0 };
        if t <= first.time {
            return first.value;
        }
        if t >= last.time {
            return last.value;
        }
        let i = k.iter().rposition(|k| k.time <= t).unwrap_or(0);
        let (a, b) = (&k[i], &k[i + 1]);
        let dt = b.time - a.time;
        if dt <= 0.0 || !a.out_slope.is_finite() || !b.in_slope.is_finite() {
            return a.value;
        }
        let s = (t - a.time) / dt;
        let (wa, wb) = (a.weighted_mode & 2 != 0, b.weighted_mode & 1 != 0);
        if wa || wb {
            // Weighted tangents: a Bézier whose x is solved for s.
            let (x1, x2) = (if wa { a.out_weight } else { 1.0 / 3.0 }, 1.0 - if wb { b.in_weight } else { 1.0 / 3.0 });
            let bez = |p0: f32, p1: f32, p2: f32, p3: f32, u: f32| {
                let v = 1.0 - u;
                v * v * v * p0 + 3.0 * v * v * u * p1 + 3.0 * v * u * u * p2 + u * u * u * p3
            };
            let (mut lo, mut hi) = (0.0f32, 1.0f32);
            for _ in 0..24 {
                let mid = 0.5 * (lo + hi);
                if bez(0.0, x1, x2, 1.0, mid) < s { lo = mid } else { hi = mid }
            }
            let u = 0.5 * (lo + hi);
            return bez(a.value, a.value + a.out_slope * x1 * dt, b.value - b.in_slope * (1.0 - x2) * dt, b.value, u);
        }
        let (s2, s3) = (s * s, s * s * s);
        (2.0 * s3 - 3.0 * s2 + 1.0) * a.value
            + (s3 - 2.0 * s2 + s) * a.out_slope * dt
            + (3.0 * s2 - 2.0 * s3) * b.value
            + (s3 - s2) * b.in_slope * dt
    }
}

/// One `VRCPhysBone`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PhysBoneSettings {
    /// The name of the object the component sits on.
    pub object: String,
    pub enabled: bool,
    /// The component's `version`: 0 is PhysBones 1.0, 1 is 1.1.
    pub version: i32,
    /// 0 simplified, 1 advanced.
    pub integration_type: i32,
    /// `rootTransform`, or the component's own object when it is empty.
    pub root: usize,
    pub ignore: Vec<usize>,
    pub ignore_other_phys_bones: bool,
    pub endpoint_position: Vec3,
    /// 0 ignore, 1 first, 2 average.
    pub multi_child_type: i32,
    pub pull: f32,
    pub pull_curve: Curve,
    /// `spring`; the inspector calls it momentum when the integration is advanced.
    pub spring: f32,
    pub spring_curve: Curve,
    pub stiffness: f32,
    pub stiffness_curve: Curve,
    pub gravity: f32,
    pub gravity_curve: Curve,
    pub gravity_falloff: f32,
    pub gravity_falloff_curve: Curve,
    /// 0 all motion, 1 world.
    pub immobile_type: i32,
    pub immobile: f32,
    pub immobile_curve: Curve,
    /// 0 no, 1 yes, 2 other (the filter says).
    pub allow_collision: i32,
    pub radius: f32,
    pub radius_curve: Curve,
    /// Indices in the avatar's `colliders`; empty slots of the component are left out.
    pub colliders: Vec<usize>,
    /// 0 none, 1 angle, 2 hinge, 3 polar.
    pub limit_type: i32,
    pub max_angle_x: f32,
    pub max_angle_x_curve: Curve,
    pub max_angle_z: f32,
    pub max_angle_z_curve: Curve,
    /// Degrees.
    pub limit_rotation: Vec3,
    pub limit_rotation_x_curve: Curve,
    pub limit_rotation_y_curve: Curve,
    pub limit_rotation_z_curve: Curve,
    pub allow_grabbing: i32,
    pub allow_posing: i32,
    pub snap_to_hand: bool,
    pub grab_movement: f32,
    pub max_stretch: f32,
    pub max_stretch_curve: Curve,
    pub max_squish: f32,
    pub max_squish_curve: Curve,
    pub stretch_motion: f32,
    pub stretch_motion_curve: Curve,
    pub is_animated: bool,
    pub reset_when_disabled: bool,
    pub parameter: String,
}

/// One `VRCPhysBoneCollider`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ColliderSettings {
    pub object: String,
    pub enabled: bool,
    /// 0 sphere, 1 capsule, 2 plane (its normal is +Y).
    pub shape_type: i32,
    pub inside_bounds: bool,
    pub radius: f32,
    pub height: f32,
    pub position: Vec3,
    pub rotation: Quat,
    pub bones_as_spheres: bool,
    /// `rootTransform`, or the component's own object when it is empty.
    pub root: usize,
}
