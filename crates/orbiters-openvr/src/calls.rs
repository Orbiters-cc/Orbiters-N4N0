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

// ------------------------------------------------------------------------------------------------ every call, by entry
//
// Batch 1230 (stream "idle"): the resource map counts every call this process makes into SteamVR, per interface and per entry
// of its function table, so that "SteamVR calls a second by kind" is a number read from the program itself, in the stand-in
// bench and in a live session alike. Off (the default) it costs one relaxed load of a flag per call.

use std::sync::atomic::{AtomicBool, AtomicUsize};

/// Interfaces' tables this process has been given, in the order first seen.
const TABLES: usize = 12;
/// The longest table counted (IVROverlay_028 has about 90 entries).
const ENTRIES: usize = 128;

static BY_ENTRY_ON: AtomicBool = AtomicBool::new(false);
static TABLE_AT: [AtomicUsize; TABLES] = [const { AtomicUsize::new(0) }; TABLES];
static TABLE_NAME: std::sync::Mutex<[&str; TABLES]> = std::sync::Mutex::new([""; TABLES]);
static BY_ENTRY: [[AtomicU64; ENTRIES]; TABLES] = [const { [const { AtomicU64::new(0) }; ENTRIES] }; TABLES];

/// Counting of every call by entry starts (`true`) or stops. Read once from `ORBITERS_STEAMVR_CALLS=1` by [`from_env`].
pub fn count_entries(on: bool) {
    BY_ENTRY_ON.store(on, Ordering::Relaxed);
}

/// Whether every call is counted.
pub fn counting_entries() -> bool {
    BY_ENTRY_ON.load(Ordering::Relaxed)
}

/// Turns counting on when the environment asks for it (`ORBITERS_STEAMVR_CALLS=1`): the switch a live session's measure uses.
pub fn from_env() -> bool {
    let on = std::env::var_os("ORBITERS_STEAMVR_CALLS").is_some_and(|v| v == "1");
    if on {
        count_entries(true);
    }
    on
}

/// The table at `table` is `version`'s (called as an interface is looked up).
pub(crate) fn note_table(table: *const usize, version: &'static str) {
    let at = table as usize;
    let mut names = TABLE_NAME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for (slot, name) in TABLE_AT.iter().zip(names.iter_mut()) {
        let seen = slot.load(Ordering::Relaxed);
        if seen == at {
            return;
        }
        if seen == 0 {
            slot.store(at, Ordering::Relaxed);
            *name = version;
            return;
        }
    }
}

/// One call of entry `index` of the table at `table`.
#[inline]
pub(crate) fn entry_called(table: *const usize, index: usize) {
    if !BY_ENTRY_ON.load(Ordering::Relaxed) || index >= ENTRIES {
        return;
    }
    let at = table as usize;
    if let Some(slot) = TABLE_AT.iter().position(|t| t.load(Ordering::Relaxed) == at) {
        BY_ENTRY[slot][index].fetch_add(1, Ordering::Relaxed);
    }
}

/// Every entry called so far: (interface, entry, its name where known, calls). A reader keeps the last and subtracts.
pub fn entries() -> Vec<(&'static str, usize, &'static str, u64)> {
    let names = *TABLE_NAME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut out = Vec::new();
    for (slot, interface) in names.iter().enumerate().filter(|(_, n)| !n.is_empty()) {
        for (index, count) in BY_ENTRY[slot].iter().enumerate() {
            let n = count.load(Ordering::Relaxed);
            if n > 0 {
                out.push((*interface, index, entry_name(interface, index), n));
            }
        }
    }
    out
}

/// The name of entry `index` of `interface`'s table, for the entries this crate calls (Valve's `openvr_capi.h`).
pub fn entry_name(interface: &str, index: usize) -> &'static str {
    let names: &[(usize, &'static str)] = match interface.split('_').next().unwrap_or("") {
        "IVRSystem" => &[(2, "GetProjectionRaw"), (5, "GetEyeToHeadTransform"), (6, "GetTimeSinceLastVsync"), (8, "GetDXGIOutputInfo"), (12, "GetDeviceToAbsoluteTrackingPose"), (16, "GetTrackedDeviceActivityLevel"), (18, "GetTrackedDeviceIndexForControllerRole"), (19, "GetControllerRoleForTrackedDeviceIndex"), (20, "GetTrackedDeviceClass"), (21, "IsTrackedDeviceConnected"), (23, "GetFloatTrackedDeviceProperty"), (24, "GetInt32TrackedDeviceProperty"), (28, "GetStringTrackedDeviceProperty"), (30, "PollNextEvent"), (47, "AcknowledgeQuit_Exiting")],
        "IVROverlay" => &[(0, "FindOverlay"), (1, "CreateOverlay"), (11, "SetOverlayFlag"), (3, "DestroyOverlay"), (14, "SetOverlayColor"), (16, "SetOverlayAlpha"), (18, "SetOverlayTexelAspect"), (20, "SetOverlaySortOrder"), (21, "GetOverlaySortOrder"), (22, "SetOverlayWidthInMeters"), (30, "SetOverlayTextureBounds"), (33, "SetOverlayTransformAbsolute"), (35, "SetOverlayTransformTrackedDeviceRelative"), (43, "ShowOverlay"), (44, "HideOverlay"), (45, "IsOverlayVisible"), (47, "WaitFrameSync"), (48, "PollNextOverlayEvent"), (50, "SetOverlayInputMethod"), (52, "SetOverlayMouseScale"), (60, "SetOverlayTexture"), (62, "SetOverlayRaw"), (67, "CreateDashboardOverlay"), (68, "IsDashboardVisible"), (69, "IsActiveDashboardOverlay"), (75, "ShowKeyboardForOverlay"), (77, "HideKeyboard")],
        "IVRInput" => &[(0, "SetActionManifestPath"), (1, "GetActionSetHandle"), (2, "GetActionHandle"), (3, "GetInputSourceHandle"), (4, "UpdateActionState"), (5, "GetDigitalActionData"), (6, "GetAnalogActionData"), (7, "GetPoseActionDataRelativeToNow")],
        "IVRCompositor" => &[(1, "GetTrackingSpace"), (3, "GetLastPoses"), (10, "GetFrameTiming"), (11, "GetFrameTimings"), (24, "GetCurrentSceneFocusProcess"), (35, "GetMirrorTextureD3D11"), (36, "ReleaseMirrorTextureD3D11"), (47, "IsCurrentSceneFocusAppLoading")],
        "IVRSettings" => &[(1, "SetBool"), (3, "SetFloat"), (4, "SetString"), (5, "GetBool"), (7, "GetFloat"), (8, "GetString"), (10, "RemoveKeyInSection")],
        "IVRApplications" => &[(2, "IsApplicationInstalled"), (5, "GetApplicationKeyByProcessId"), (9, "LaunchDashboardOverlay"), (11, "IdentifyApplication"), (12, "GetApplicationProcessId"), (17, "SetApplicationAutoLaunch"), (18, "GetApplicationAutoLaunch")],
        _ => &[],
    };
    names.iter().find(|(i, _)| *i == index).map_or("", |(_, n)| n)
}
