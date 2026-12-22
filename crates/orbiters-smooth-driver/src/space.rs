//! Lining tracking systems up, one device's pose at a time, pure arithmetic: where its own system says it is, for the overlay to
//! measure with, and the second system's whole space moved. That goes on the pose's world-from-driver transform, so the
//! device's own position, speed and turning, which are in its driver's space, stay exactly as they came.

use crate::openvr::{DriverPose, Quaternion, TRACKING_RUNNING_OK};
use orbiters_smooth::calibrate::Rigid;

fn rigid(q: Quaternion, t: [f64; 3]) -> Option<Rigid> {
    let n = (q.w * q.w + q.x * q.x + q.y * q.y + q.z * q.z).sqrt();
    (n > 1e-9).then(|| Rigid { q: [q.w / n, q.x / n, q.y / n, q.z / n], t })
}

/// Where the device is as its own system has it, `None` while that does not track it.
pub fn raw(pose: &DriverPose) -> Option<Rigid> {
    if pose.pose_is_valid == 0 || pose.device_is_connected == 0 || pose.result != TRACKING_RUNNING_OK {
        return None;
    }
    let world = rigid(pose.q_world_from_driver_rotation, pose.vec_world_from_driver_translation)?;
    let device = rigid(pose.q_rotation, pose.vec_position)?;
    let head = rigid(pose.q_driver_from_head_rotation, pose.vec_driver_from_head_translation)?;
    Some(world.then(&device).then(&head)).filter(Rigid::finite)
}

/// `pose` with its system's space put at `place`.
pub fn apply(pose: &mut DriverPose, place: &Rigid) {
    let Some(world) = rigid(pose.q_world_from_driver_rotation, pose.vec_world_from_driver_translation) else { return };
    let Rigid { q: [w, x, y, z], t } = place.then(&world);
    pose.q_world_from_driver_rotation = Quaternion { w, x, y, z };
    pose.vec_world_from_driver_translation = t;
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_smooth::calibrate::{exp, length};

    fn quaternion(v: [f64; 3]) -> Quaternion {
        let [w, x, y, z] = exp(v);
        Quaternion { w, x, y, z }
    }

    /// Whatever transforms its driver uses, the device ends where the moved space has it, and its own motion is untouched.
    #[test]
    fn a_device_goes_where_its_space_goes() {
        let place = Rigid { q: exp([0.02, -2.0, 0.01]), t: [1.0, -0.1, 3.0] };
        let mut pose = DriverPose::at([0.3, 1.2, -0.4], quaternion([0.4, 0.2, -0.7]));
        pose.q_world_from_driver_rotation = quaternion([0.0, 0.9, 0.0]);
        pose.vec_world_from_driver_translation = [2.0, 0.0, -1.0];
        pose.q_driver_from_head_rotation = quaternion([0.0, 0.0, 0.3]);
        pose.vec_driver_from_head_translation = [0.0, 0.05, 0.1];
        pose.vec_velocity = [1.0, 2.0, 3.0];
        let before = pose;
        let want = place.then(&raw(&pose).unwrap());
        apply(&mut pose, &place);
        let is = raw(&pose).unwrap();
        assert!(length(std::array::from_fn(|k| is.t[k] - want.t[k])) < 1e-9);
        assert!(orbiters_smooth::calibrate::angle(is.q, want.q) < 1e-7);
        assert_eq!((pose.vec_position, pose.q_rotation, pose.vec_velocity), (before.vec_position, before.q_rotation, before.vec_velocity));
    }

    #[test]
    fn a_device_its_system_lost_says_nothing() {
        let good = DriverPose::at([0.0; 3], Quaternion::IDENTITY);
        assert!(raw(&good).is_some());
        assert!(raw(&DriverPose { pose_is_valid: 0, ..good }).is_none());
        assert!(raw(&DriverPose { device_is_connected: 0, ..good }).is_none());
        assert!(raw(&DriverPose { result: 1, ..good }).is_none());
        assert!(raw(&DriverPose { q_rotation: Quaternion { w: 0.0, x: 0.0, y: 0.0, z: 0.0 }, ..good }).is_none());
    }
}
