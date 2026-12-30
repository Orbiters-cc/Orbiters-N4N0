//! VRChat's OSC trackers (docs.vrchat.com/docs/osc-trackers): `/tracking/trackers/1..8` and `head`, each a position in metres and a
//! rotation in degrees, in Unity's space: left-handed, turned about z, then x, then y.

use crate::{game::place_of, Pose, Quat, Tracker};
use glam::EulerRot;

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub address: String,
    /// Three OSC floats.
    pub values: [f32; 3],
}

fn message(who: &str, what: &str, values: [f32; 3]) -> Message {
    Message { address: format!("/tracking/trackers/{who}/{what}"), values }
}

fn rotation(turn: Quat) -> [f32; 3] {
    let (y, x, z) = Quat::from_xyzw(-turn.x, -turn.y, turn.z, turn.w).normalize().to_euler(EulerRot::YXZ);
    [x.to_degrees(), y.to_degrees(), z.to_degrees()]
}

/// One bundle's messages: those that have a pose and a place of the eight. One that is lost is left out: VRChat lets it go after ten
/// seconds, and a place sent on for it would hold the limb there. VRChat moves the whole space so that `head` meets the avatar's.
pub(crate) fn messages(trackers: &[&Tracker], head: Option<&Pose>) -> Vec<Message> {
    let mut taken = [false; 9];
    let mut out = Vec::new();
    for t in trackers {
        let (Some(place), Some(pose)) = (t.part.and_then(place_of), t.pose.filter(Pose::sound)) else { continue };
        if std::mem::replace(&mut taken[place], true) {
            continue;
        }
        let who = place.to_string();
        out.push(message(&who, "position", [pose.place.x, pose.place.y, -pose.place.z]));
        out.push(message(&who, "rotation", rotation(pose.turn)));
    }
    if let Some(head) = head.filter(|h| h.sound() && !out.is_empty()) {
        out.push(message("head", "position", [head.place.x, head.place.y, -head.place.z]));
    }
    out
}

/// Turns VRChat's idea of the trackers' space to the way the head looks: sent once, at a reset, with the headset's turn. Sent all the
/// time it would drag the body along with every look aside.
pub fn face(head: Quat) -> Message {
    let ahead = head * glam::Vec3::NEG_Z;
    message("head", "rotation", [0.0, ahead.x.atan2(-ahead.z).to_degrees(), 0.0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Part, Source, State, Vec3};

    #[test]
    fn a_turn_arrives_as_unity_reads_it() {
        let pose = |turn| Pose { at_ns: 1, place: Vec3::new(0.3, 1.0, -2.0), turn, speed: None };
        let sent = |turn| {
            let t = Tracker {
                serial: "a".into(),
                name: None,
                source: Source::Slime,
                part: Some(Part::Hip),
                state: State::Good,
                battery: None,
                pose: Some(pose(turn)),
            };
            messages(&[&t], None)
        };
        let left = sent(Quat::from_rotation_y(90f32.to_radians()));
        assert_eq!((left[0].address.as_str(), left[0].values), ("/tracking/trackers/1/position", [0.3, 1.0, 2.0]), "two metres ahead is +z in Unity");
        assert!((left[1].values[1] + 90.0).abs() < 0.01, "a quarter to the left is -90 there: {:?}", left[1]);
        assert!((face(Quat::from_rotation_y(90f32.to_radians())).values[1] + 90.0).abs() < 0.01);
        // Any turn: put together again as Unity does (y * x * z), it moves a point to the mirror image of where ours does.
        let turn = Quat::from_euler(EulerRot::XYZ, 0.7, -1.9, 2.4);
        let [x, y, z] = sent(turn)[1].values.map(f32::to_radians);
        let unity = Quat::from_rotation_y(y) * Quat::from_rotation_x(x) * Quat::from_rotation_z(z);
        let (p, mirror) = (Vec3::new(0.2, -0.5, 0.9), Vec3::new(1.0, 1.0, -1.0));
        assert!((unity * (p * mirror)).distance((turn * p) * mirror) < 1e-4);
    }
}
