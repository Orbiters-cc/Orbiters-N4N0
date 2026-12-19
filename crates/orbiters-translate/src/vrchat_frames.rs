//! How late VRChat's picture shows what the sticks did (batch 1227, translate-turns).
//!
//! The overlay reads the sticks every turn (about 11 ms) and could move what it places at once; VRChat reads them once a frame,
//! as it gets its poses (`WaitGetPoses`), and its picture of that frame stays on the headset until its next frame is ready: one
//! vsync at full rate, two or more when VRChat runs slower than the display (half rate, motion smoothing, a heavy world). A stick
//! turn applied to our translations at once runs ahead of VRChat's world by that age (at 200 degrees a second and a 28 ms frame,
//! 5.6 degrees: the owner's "falls apart when turning"). This works out, every turn and from what SteamVR's compositor says of
//! its last frames (never a constant: VRChat runs from about 17 to 90 frames a second and changes in the middle of a turn), how
//! old VRChat's input is in the picture that the overlay's next transform will be shown beside.
//!
//! The ages are worked out by the overlay's one clock of VRChat's frames (the desktop's `overlay::vrchat_frame`, shared with the
//! held camera's tools: one answer to which of VRChat's frames is up when); this is what [`crate::motion::Locomotion`] takes.

/// The longest age taken (seconds): beyond it VRChat is stalled or loading, and nothing of the sticks is held back.
pub const MOST_AGE_S: f32 = 0.15;

/// How old VRChat's inputs are now (seconds before now).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inputs {
    /// The input of the picture that will be on the headset at the next vsync, beside the overlay's next transform.
    pub shown_next: f32,
    /// The input of the frame VRChat makes now: where its world is, not yet shown. Below 0 (at most a frame) when VRChat reads it
    /// a moment after now, as at full rate just after the vsync.
    pub newest: f32,
    /// SteamVR's motion smoothing draws the vsyncs between VRChat's frames, carrying its newest frame on along its motion: what
    /// is shown moves on between VRChat's frames rather than standing still.
    pub smoothed: bool,
}
