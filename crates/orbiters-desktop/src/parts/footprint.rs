//! The whole computer beside Orbiters' footprint (batch 1201 C round 5, Enzo: "it would be nice if it could give more numbers
//! like how much CPU, GPU and RAM it takes"): measured by `controller::n4n0` only while a footprint panel shows (the window's
//! Footprint card, the overlay's sheet), every two seconds; at rest, nothing is measured and this stays empty.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Machine {
    /// Logical processors: what "cores" counts.
    pub cores: u16,
    /// The whole processor busy over the last two seconds, percent.
    pub cpu_percent: Option<f32>,
    /// Physical memory: in all and in use, MB.
    pub memory_total_mb: Option<f32>,
    pub memory_used_mb: Option<f32>,
    /// The graphics card busy (its busiest kind of engine, percent) and its dedicated memory in use (MB).
    pub gpu_percent: Option<f32>,
    pub vram_used_mb: Option<f32>,
    /// A panel asks for these (they are measured now).
    pub watched: bool,
    /// Windows' graphics counters did not answer (or this is not Windows): the GPU figures cannot be given here.
    pub gpu_unavailable: bool,
    /// The N4N0 page's Live view shows (batch 1208): this is measured every second, and the overlay's loop (or the desktop
    /// panels') sends its last second of frames (`crate::perf::live`).
    #[serde(default)]
    pub live: bool,
    /// The Live view's last points, newest last (`crate::perf::live::TAIL` of them): the window keeps the five minutes.
    #[serde(default)]
    pub tail: Vec<crate::perf::live::LivePoint>,
}
