//! What SteamVR tracks, as the avatar's body takes it (`orbiters_character::wear`): which device is what, read now and then, and where each
//! is, read every frame.
use orbiters_character::glam::{Mat3, Quat, Vec3};
use orbiters_character::wear::{Pose, Role, Seen, What};
use orbiters_openvr as vr;

/// A device that is part of the person, or may be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Device {
    pub id: u32,
    /// Of its serial number: the same tomorrow, and nobody reads the number out of it.
    pub key: u64,
    pub what: What,
    pub system: u64,
    pub said: Option<Role>,
}

/// SteamVR's name for a tracker's place, as its tracker settings give it ([`vr::role_name`]).
fn role(name: &str) -> Option<Role> {
    Some(match name {
        "waist" => Role::Waist,
        "chest" => Role::Chest,
        "left_foot" | "left_ankle" => Role::FootL,
        "right_foot" | "right_ankle" => Role::FootR,
        "left_knee" => Role::KneeL,
        "right_knee" => Role::KneeR,
        "left_elbow" | "left_shoulder" | "left_wrist" => Role::ElbowL,
        "right_elbow" | "right_shoulder" | "right_wrist" => Role::ElbowR,
        "camera" | "keyboard" | "handed" => Role::Other,
        _ => return None,
    })
}

/// A name as a number, the same in every version of this (it is kept on disk): FNV-1a.
fn told(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

pub fn devices(steamvr: &vr::Client) -> Vec<Device> {
    (0..vr::MAX_DEVICES as u32)
        .filter(|i| steamvr.is_connected(*i))
        .filter_map(|id| {
            let (class, hand) = (steamvr.device_class(id), steamvr.controller_role(id));
            let what = match (class, hand) {
                (vr::DeviceClass::Hmd, _) if id == 0 => What::Head,
                (vr::DeviceClass::Controller, vr::ControllerRole::LeftHand) => What::HandL,
                (vr::DeviceClass::Controller, vr::ControllerRole::RightHand) => What::HandR,
                (vr::DeviceClass::GenericTracker, _) => What::Tracker,
                _ => return None,
            };
            let named = |prop| steamvr.string_property(id, prop).map_or(0, |s| told(&s));
            let said = (what == What::Tracker).then(|| role(&vr::role_name(class, hand, steamvr.string_property(id, vr::prop::CONTROLLER_TYPE).as_deref()))).flatten();
            Some(Device { id, key: named(vr::prop::SERIAL_NUMBER), what, system: named(vr::prop::TRACKING_SYSTEM_NAME), said })
        })
        .collect()
}

/// A place as SteamVR gives it.
pub fn pose(m: &vr::Matrix34) -> Pose {
    let c = |k: usize| Vec3::new(m.m[0][k], m.m[1][k], m.m[2][k]);
    Pose::new(c(3), Quat::from_mat3(&Mat3::from_cols(c(0), c(1), c(2))).normalize())
}

pub fn matrix(p: Pose) -> vr::Matrix34 {
    let r = Mat3::from_quat(p.turn);
    let row = |k: usize| [r.x_axis[k], r.y_axis[k], r.z_axis[k], p.at[k]];
    vr::Matrix34 { m: [row(0), row(1), row(2)] }
}

/// `ETrackingResult_Running_OK`.
const RUNNING: i32 = 200;

/// Since when SteamVR only guesses where each is, seconds.
pub type Guessed = [f32; vr::MAX_DEVICES];

/// So long a guess of SteamVR's is as good as sight, seconds: a tracker that goes fast is out of sight for a frame or two, and SteamVR goes on by what
/// it feels itself. A leg that was kicked was let go of for each of those (2026-12-30).
const GUESSES: f32 = 0.25;

/// Where they are now, `dt` seconds after the last time. One whose place has only been guessed for a while counts as not tracked, but for the headset:
/// a body has to be somewhere.
pub fn places(devices: &[Device], poses: &[vr::Pose; vr::MAX_DEVICES], guessed: &mut Guessed, dt: f32, out: &mut Vec<Seen>) {
    out.clear();
    out.extend(devices.iter().map(|d| {
        let p = &poses[d.id as usize];
        let since = &mut guessed[d.id as usize];
        // (Of one that was not seen at all just now there is nothing to go on from.)
        *since = if !p.pose_is_valid { f32::INFINITY } else if p.tracking_result == RUNNING { 0.0 } else { *since + dt };
        let sure = p.pose_is_valid && (d.what == What::Head || *since < GUESSES);
        Seen { id: d.id, key: d.key, what: d.what, system: d.system, pose: sure.then(|| pose(&p.device_to_absolute)), said: d.said }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_goes_there_and_back() {
        let p = Pose::new(Vec3::new(0.3, 1.6, -2.0), Quat::from_euler(orbiters_character::glam::EulerRot::YXZ, 0.7, -0.3, 0.2));
        let back = pose(&matrix(p));
        assert!((back.at - p.at).length() < 1e-6 && back.turn.angle_between(p.turn) < 1e-3);
    }

    #[test]
    fn a_tracker_that_is_lost_has_no_place() {
        let device = |id, what| Device { id, key: 0, what, system: 1, said: None };
        let mut poses = [vr::Pose::default(); vr::MAX_DEVICES];
        poses[..3].iter_mut().for_each(|p| (p.pose_is_valid, p.tracking_result, p.device_to_absolute) = (true, 201, vr::Matrix34::IDENTITY));
        poses[2].tracking_result = RUNNING;
        let mut out = vec![];
        let all = [device(0, What::Head), device(1, What::Tracker), device(2, What::Tracker), device(3, What::HandL)];
        let mut guessed = [f32::INFINITY; vr::MAX_DEVICES];
        let mut there = |poses: &[vr::Pose; vr::MAX_DEVICES], dt: f32| {
            places(&all, poses, &mut guessed, dt, &mut out);
            out.iter().map(|s| s.pose.is_some()).collect::<Vec<_>>()
        };
        assert_eq!(there(&poses, 0.01), [true, false, true, false]);
        // Out of sight for a moment it is where SteamVR feels it to be, and for longer it is nowhere until it is seen again.
        poses[2].tracking_result = 201;
        assert_eq!(there(&poses, 0.1), [true, false, true, false]);
        assert_eq!(there(&poses, 0.1), [true, false, true, false]);
        assert_eq!(there(&poses, 0.1), [true, false, false, false]);
        poses[2].tracking_result = RUNNING;
        assert_eq!(there(&poses, 0.1), [true, false, true, false]);
        poses[2].pose_is_valid = false;
        assert_eq!(there(&poses, 0.01), [true, false, false, false]);
    }

    #[test]
    fn steamvr_s_names_for_a_tracker_s_place() {
        assert_eq!((role("waist"), role("left_foot"), role("right_elbow"), role("handed"), role("")), (Some(Role::Waist), Some(Role::FootL), Some(Role::ElbowR), Some(Role::Other), None));
    }
}
