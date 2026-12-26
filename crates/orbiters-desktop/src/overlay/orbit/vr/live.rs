//! The overlay's sheets as SteamVR overlays, in the VR sandbox's SteamVR with its emulated headset (batch 1211, live test of the GPU sheet),
//! `#[ignore]`d: [`OrbitVr`] turned as the overlay's loop turns it ([`crate::overlay`]'s `session`, from its `Cx` down, with its pacing: one
//! turn a refresh just after SteamVR's vsync while something moves), the standalone menu opened in front of the headset, its sheets opened
//! and scrolled, the headset's eyes captured by the sandbox's probe. The presenter has no device for its first seconds
//! (`ORBITERS_LIVE_DEVICE_LATE_S`), as when the headset's GPU is not ready yet: raw pixels first, then the GPU.
//!
//! Nothing of the person's is reached: `ORBITERS_SETUP_SANDBOX=<folder>` must be set. No SteamVR actions are loaded (no manifest written, saved
//! bindings untouched), and the overlays have a key of their own. `ORBITERS_LIVE_OUT` is the folder written to; `ORBITERS_VR_SANDBOX_PY` the
//! sandbox's `sandbox.py` and `ORBITERS_VR_SANDBOX_OWNER` the turn's owner, for its eye captures and overlay reads.

use super::*;
use std::io::Write as _;
