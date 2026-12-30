//! What the game is given, and by which of the two ways. Never both: VRChat would hold two bodies in two spaces.

use crate::{osc, Part, Pose, Source, State, Tracker};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Real OpenVR trackers through the engine ([`crate::block`]).
    OpenVr,
    /// VRChat's OSC trackers ([`crate::osc`]).
    Osc,
}

/// What this session can do: the engine names `trackers` among its VR features; VRChat takes OSC.
#[derive(Clone, Copy, Debug, Default)]
pub struct Offers {
    pub engine: bool,
    pub osc: bool,
}

/// Asked once, before the game starts, and kept to its end: the engine looks for the block only then.
pub fn choose(wish: Option<Way>, offers: Offers) -> Option<Way> {
    let can = |way: &Way| match way {
        Way::OpenVr => offers.engine,
        Way::Osc => offers.osc,
    };
    wish.filter(can).or_else(|| [Way::OpenVr, Way::Osc].into_iter().find(can))
}

#[derive(Debug, PartialEq)]
pub enum Out<'a> {
    /// For [`crate::block::Block::write`].
    Block(Vec<&'a Tracker>),
    /// For one bundle.
    Osc(Vec<osc::Message>),
}

/// What goes to the game now. `head` is the root of the head (the top of the neck) in the trackers' space, for OSC alone.
pub fn out<'a>(way: Way, trackers: &'a [Tracker], head: Option<&Pose>) -> Out<'a> {
    let chosen = chosen(trackers);
    match way {
        Way::OpenVr => Out::Block(chosen),
        Way::Osc => Out::Osc(osc::messages(&chosen, head)),
    }
}

/// SteamVR's own are in the game already. One on the headset or in a hand is there to line rooms up. And where a tracker that knows its
/// place is worn, the point SlimeVR works out for the same place stays away: also while that tracker is lost, or the body would jump
/// between the two.
fn chosen(trackers: &[Tracker]) -> Vec<&Tracker> {
    let body = |t: &&Tracker| t.source != Source::SteamVr && !matches!(t.part, Some(Part::Head | Part::Neck | Part::LeftHand | Part::RightHand));
    let worn = |place| trackers.iter().filter(body).any(|t| t.source != Source::Slime && t.state != State::Off && t.part.and_then(place_of) == Some(place));
    trackers.iter().filter(body).filter(|t| t.source != Source::Slime || t.part.and_then(place_of).is_some_and(|p| !worn(p))).collect()
}

/// The eight places VRChat knows, under the numbers SlimeVR gives them over OSC.
pub(crate) fn place_of(part: Part) -> Option<usize> {
    use Part::*;
    Some(match part {
        Hip | LowerWaist | UpperWaist => 1,
        LeftFoot | LeftAnkle => 2,
        RightFoot | RightAnkle => 3,
        LeftKnee | LeftUpperLeg | LeftLowerLeg => 4,
        RightKnee | RightUpperLeg | RightLowerLeg => 5,
        UpperChest | LowerChest => 6,
        LeftElbow | LeftUpperArm | LeftLowerArm | LeftShoulder => 7,
        RightElbow | RightUpperArm | RightLowerArm | RightShoulder => 8,
        Head | Neck | LeftWrist | RightWrist | LeftHand | RightHand => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracker(serial: &str, source: Source, part: Part, state: State) -> Tracker {
        Tracker { serial: serial.into(), name: None, source, part: Some(part), state, battery: None, pose: None }
    }

    #[test]
    fn one_tracker_a_place_and_none_the_game_has_already() {
        let mut all = vec![
            tracker("N4N0-hip", Source::Slime, Part::Hip, State::Good),
            tracker("N4N0-left_foot", Source::Slime, Part::LeftFoot, State::Good),
            tracker("LHR-1", Source::BaseStations, Part::LowerWaist, State::Good),
            tracker("LHR-2", Source::BaseStations, Part::Head, State::Good),
            tracker("LHR-3", Source::SteamVr, Part::RightFoot, State::Good),
        ];
        let given = |all: &[Tracker]| match out(Way::OpenVr, all, None) {
            Out::Block(list) => list.into_iter().map(|t| t.serial.clone()).collect::<Vec<_>>(),
            Out::Osc(_) => panic!("the other way"),
        };
        assert_eq!(given(&all), ["N4N0-left_foot", "LHR-1"]);
        all[2].state = State::Lost;
        assert_eq!(given(&all), ["N4N0-left_foot", "LHR-1"], "a lost tracker keeps its place");
        all[2].state = State::Off;
        assert_eq!(given(&all), ["N4N0-hip", "N4N0-left_foot", "LHR-1"]);
    }
}
