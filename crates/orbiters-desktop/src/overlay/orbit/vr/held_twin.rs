//! The held camera's tools as VRChat's own frame has its panel (batch 1227, stream B).
//!
//! VRChat draws the camera panel it carries at the controller pose of ITS frame: the pose SteamVR predicted, at that frame's
//! `WaitGetPoses`, for when the frame lights the displays. That picture then stays up for the whole of VRChat's frame (two vsyncs
//! at 36 fps on a 72 Hz headset). Our tools used a fresh prediction at every overlay turn (about 89 a second): relative to the
//! panel they ran ahead by anything from nothing to a whole VRChat frame, a sawtooth that a wrist turn multiplies by the tool's
//! lever (200 deg/s, 27.8 ms, 25 cm: 24 mm).
//!
//! [`FrameTwin`] keeps VRChat's frame clock: which compositor frame is shown when, from `GetFrameTimings`, and the moment each
//! frame's poses were for (its "render moment"), learnt on the head, where the truth is free: the compositor keeps the head pose
//! each frame was drawn with (`hmd_pose`), and SteamVR's pose history says when the head was there. The same moment is then used
//! for the controllers (VRChat reads all poses from one `WaitGetPoses`), and one sample of the hands per VRChat frame is held for
//! every vsync that frame is shown on.
//!
//! What is assumed and not proven here (see the batch notes): that VRChat's controllers are drawn at the head's moment (no late
//! update of the hands), and that Virtual Desktop's repeated present shows VRChat's frame without moving the hands in it.
//!
//! VRChat's frame clock itself is shared now ([`crate::overlay::vrchat_frame`], batch 1227: one clock for the camera's tools and
//! the translations); this keeps how the held camera's tools are placed by it.

pub use crate::overlay::vrchat_frame::*;
#[cfg(test)]
use std::time::{Duration, Instant};
use crate::overlay::orbit::camera_reckon::{then, undone};
use orbiters_openvr::Matrix34;

/// `frame` (the camera's panel carried by `hand_now`, as our turn's prediction has the hand) put in the hand as VRChat's frame has it,
/// `hand_twin`: what was done to the panel in the hand's frame (its grip, any correction) is kept.
pub fn retimed(frame: &Matrix34, hand_now: &Matrix34, hand_twin: &Matrix34) -> Matrix34 {
    then(hand_twin, &then(&undone(hand_now), frame))
}

/// How the held camera's tools are told to SteamVR (`ORBITERS_CAMERA_CARRY`, for comparing in a headset, or in a sandbox turn the
/// first word of `camera-carry.txt` in its logs folder, `ORBITERS_SANDBOX_LOGS`: the sandbox starts the app with its own
/// environment; the default is [`Carry::Device`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carry {
    /// As before batch 1227: in the room, at our turn's prediction.
    Turn,
    /// In the room, at VRChat's frame's hands, held for the frame (fewest calls; frozen while our loop stalls).
    Frame,
    /// Relative to the holding controller, offset by what separates VRChat's frame's hand from the hand at the display: SteamVR keeps
    /// them on the controller at every vsync, also while our loop stalls.
    Device,
}

impl Carry {
    pub fn chosen() -> Self {
        static CHOSEN: std::sync::OnceLock<Carry> = std::sync::OnceLock::new();
        *CHOSEN.get_or_init(|| {
            let sandboxed = || std::env::var_os("ORBITERS_SANDBOX_LOGS").and_then(|logs| std::fs::read_to_string(std::path::Path::new(&logs).join("camera-carry.txt")).ok());
            Self::named(std::env::var("ORBITERS_CAMERA_CARRY").ok().or_else(sandboxed).as_deref())
        })
    }

    fn named(name: Option<&str>) -> Self {
        match name.map(str::trim) {
            Some("turn") => Carry::Turn,
            Some("frame") => Carry::Frame,
            _ => Carry::Device,
        }
    }
}

/// The path that placed the held camera's tools this turn, for `vr-test.log` (`held twin:` lines) and stream A's recorder
/// (`CodePath` there: "device carry" is [`HeldPath::Device`] and [`HeldPath::Frame`]; "pinned/pending" is gone with the pin).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldPath {
    /// Not held: the panel lies, the tools are in the room.
    Lying,
    /// Held, VRChat's clock not learnt yet: our turn's prediction (as before).
    TurnPrediction,
    /// Held, at VRChat's frame's hands, in the room.
    Frame,
    /// Held, at VRChat's frame's hands, carried by the controller.
    Device,
}

#[cfg(test)]
#[path = "held_twin_tests.rs"]
mod tests;

