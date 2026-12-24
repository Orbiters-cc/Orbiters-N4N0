//! Sound for Orbiters - N4N0: the interface sounds (computed, not shipped as files), a call's two rings (recordings), a player on the default output
//! device and the microphone monitor of the settings' mic test.

#[cfg(target_os = "macos")]
pub mod coreaudio;
mod device;
mod fft;
mod rings;
pub mod sounds;
pub mod synth;

pub use device::{Duplex, MicMonitor, Output, PcmStream, RATE};
pub use rings::{Ring, Ringing};
pub use synth::{render, Sound};
