//! What this process asked of SteamVR's overlays and compositor, counted (batch 1212): the performance record says per second how
//! many pictures went to SteamVR, how many times it was told to show, hide or place an overlay, how often the loop waited on the
//! compositor and how often a graphics queue was flushed, so that "a panel costs the headset nothing at rest" can be read from a
//! session's own record. A relaxed atomic addition per call: nothing else.

use std::sync::atomic::{AtomicU64, Ordering};

/// The kinds of calls counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    /// `SetOverlayTexture` and `SetOverlayRaw`: a picture the compositor takes anew.
    Texture,
    /// `ShowOverlay`, `HideOverlay`.
    Visibility,
    /// Where an overlay is and how it looks: its transforms, width, alpha, texel aspect, texture bounds.
    Placement,
    /// `WaitFrameSync`.
    FrameWait,
    /// A D3D11 upload of pixels to an overlay's texture (`UpdateSubresource`).
    Upload,
    /// A D3D11 render into an overlay's texture (the GPU sheet).
    Render,
    /// A D3D11 context flush of the overlays' device.
    Flush,
    /// Poses read (`GetDeviceToAbsoluteTrackingPose`).
    Poses,
}

impl Call {
    pub const ALL: [Call; 8] = [Call::Texture, Call::Visibility, Call::Placement, Call::FrameWait, Call::Upload, Call::Render, Call::Flush, Call::Poses];

    pub fn key(self) -> &'static str {
        match self {
            Call::Texture => "texture",
            Call::Visibility => "visibility",
            Call::Placement => "placement",
            Call::FrameWait => "frame_wait",
            Call::Upload => "upload",
            Call::Render => "render",
            Call::Flush => "flush",
            Call::Poses => "poses",
        }
    }
}

static COUNTS: [AtomicU64; Call::ALL.len()] = [const { AtomicU64::new(0) }; Call::ALL.len()];

/// One call of `kind` was made.
pub fn count(kind: Call) {
    COUNTS[kind as usize].fetch_add(1, Ordering::Relaxed);
}

/// Every count since the process started, in [`Call::ALL`]'s order: a reader keeps the last and subtracts.
pub fn now() -> [u64; Call::ALL.len()] {
    std::array::from_fn(|i| COUNTS[i].load(Ordering::Relaxed))
}
