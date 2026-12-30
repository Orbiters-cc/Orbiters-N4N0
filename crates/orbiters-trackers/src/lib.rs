//! Body trackers of every kind (SlimeVR's, base stations', SteamVR's) in one model. The pages, the sync and the way into the game know
//! only this; each kind has an adapter of its own (`orbiters-slimevr`). Pure: no sockets, no clock, no files.
//!
//! Space: metres, right-handed, +y up, -z ahead, the floor at 0 (OpenXR's STAGE). Times are nanoseconds of one steady clock of this
//! computer, the caller's: on a Mac the engine wants CLOCK_UPTIME_RAW.

pub mod block;
pub mod game;
#[cfg(target_os = "macos")]
pub mod memory;
pub mod osc;
pub mod record;

pub use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Slime,
    BaseStations,
    /// SteamVR has it and gives it to the game itself.
    SteamVr,
    OtherComputer,
}

macro_rules! parts {
    ($($part:ident $name:literal),* $(,)?) => {
        /// Where on the body something is worn. Its names in synced records are these, for good.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum Part { $(#[serde(rename = $name)] $part),* }

        impl Part {
            pub const ALL: &[Part] = &[$(Part::$part),*];
            pub fn name(self) -> &'static str {
                match self { $(Part::$part => $name),* }
            }
        }
    };
}
parts! {
    Head "head", Neck "neck", UpperChest "upper_chest", LowerChest "lower_chest", UpperWaist "upper_waist", LowerWaist "lower_waist", Hip "hip",
    LeftShoulder "left_shoulder", RightShoulder "right_shoulder", LeftUpperArm "left_upper_arm", RightUpperArm "right_upper_arm",
    LeftElbow "left_elbow", RightElbow "right_elbow", LeftLowerArm "left_lower_arm", RightLowerArm "right_lower_arm",
    LeftWrist "left_wrist", RightWrist "right_wrist", LeftHand "left_hand", RightHand "right_hand",
    LeftUpperLeg "left_upper_leg", RightUpperLeg "right_upper_leg", LeftKnee "left_knee", RightKnee "right_knee",
    LeftLowerLeg "left_lower_leg", RightLowerLeg "right_lower_leg", LeftAnkle "left_ankle", RightAnkle "right_ankle",
    LeftFoot "left_foot", RightFoot "right_foot",
}

impl Part {
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|p| p.name() == name)
    }
}

/// How a tracker does. A low battery is no state: a tracker can be good and nearly empty ([`Tracker::battery`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Good,
    /// It tracks, but hears its computer badly or sees too few base stations.
    Weak,
    /// Switched on a moment ago and not heard or seen now: it keeps its place in the game.
    Lost,
    Off,
    /// It tracks, and nobody said yet where it is worn.
    NotPlaced,
    /// It says itself that something in it does not work.
    Broken,
    /// It is not used before its own software is updated.
    NeedsUpdate,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Battery {
    /// 0 to 1.
    pub share: f32,
    pub charging: bool,
}

/// In the room, measured or worked out: never a guess, for the game carries a pose forward by it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speed {
    /// Metres and radians a second.
    pub linear: Vec3,
    pub angular: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The moment it is true for.
    pub at_ns: i64,
    pub place: Vec3,
    pub turn: Quat,
    pub speed: Option<Speed>,
}

impl Pose {
    /// Numbers a game can be given.
    pub fn sound(&self) -> bool {
        self.place.is_finite() && self.place.length() < 100.0 && self.turn.is_finite() && (self.turn.length() - 1.0).abs() < 0.05
    }
}

/// One tracker the person wears, or one point of the body a kind works out from several (SlimeVR's sensors only turn: what the game
/// gets of them are points).
#[derive(Clone, Debug, PartialEq)]
pub struct Tracker {
    /// Its own for good. A point's is fixed by its part ([`point_serial`]), so another sensor there changes nothing for the game.
    pub serial: String,
    /// What the person calls it.
    pub name: Option<String>,
    pub source: Source,
    pub part: Option<Part>,
    pub state: State,
    pub battery: Option<Battery>,
    /// Only while it is known where it is: never an old one, never a made-up one.
    pub pose: Option<Pose>,
}

/// The serial of a body point that is worked out, not worn.
pub fn point_serial(part: Part) -> String {
    format!("N4N0-{}", part.name())
}
