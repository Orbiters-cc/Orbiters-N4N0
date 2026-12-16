//! `IVRInput_011`: actions an overlay application reads alongside the scene application (layouts from Valve's public
//! `openvr_capi.h`). The actions and their default bindings come from an action manifest (a JSON file).

use crate::{entry, Client, Error};
use std::ffi::CString;
use std::path::Path;

pub const INPUT_VERSION: &str = "IVRInput_011";

pub type ActionSetHandle = u64;
pub type ActionHandle = u64;
/// A device path (`/user/hand/left`) for an action set restricted to it.
pub type InputSourceHandle = u64;

/// `k_nActionSetOverlayGlobalPriorityMin` (openvr.h, "Experimental global action set priority"): an overlay
/// application's action set at or above this takes the inputs it binds from the scene application while it is active.
/// It only works with SteamVR's developer setting "Experimental overlay input overrides" ([`crate::GLOBAL_PRIORITY_KEY`]);
/// `..Max` is 0x01FFFFFF and nothing may be at or above 0x02000000.
pub const OVERLAY_GLOBAL_PRIORITY_MIN: i32 = 0x0100_0000;

/// An action set made active this frame, for one device or all, at a priority.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActiveSet {
    pub set: ActionSetHandle,
    /// Only for this device (`0`: all).
    pub device: InputSourceHandle,
    pub priority: i32,
}

/// `VRActiveActionSet_t` (32 bytes).
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
struct ActiveActionSet {
    action_set: ActionSetHandle,
    restricted_to_device: u64,
    secondary_action_set: ActionSetHandle,
    padding: u32,
    priority: i32,
}

/// `InputAnalogActionData_t` (48 bytes).
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct AnalogData {
    pub active: bool,
    pub active_origin: u64,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub delta_x: f32,
    pub delta_y: f32,
    pub delta_z: f32,
    pub update_time: f32,
}

/// `InputDigitalActionData_t` (24 bytes).
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct DigitalData {
    pub active: bool,
    pub active_origin: u64,
    /// Pressed.
    pub state: bool,
    /// Pressed or let go since the last update.
    pub changed: bool,
    pub update_time: f32,
}

/// `InputPoseActionData_t` (96 bytes on Windows: the origin handle is 8-aligned, the pose after it).
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct PoseData {
    pub active: bool,
    pub active_origin: u64,
    pub pose: crate::Pose,
}

pub struct Input<'a> {
    table: *const usize,
    _connected: &'a std::sync::Mutex<bool>,
}

impl Client {
    pub fn input(&self) -> Result<Input<'_>, Error> {
        Ok(Input { table: self.table(&self.input_table, INPUT_VERSION)?, _connected: &self.connected })
    }

    /// Like HeadPoseSource, an already resolved table only. Never share Client's lazy caches.
    pub fn input_source(&self) -> Result<InputSource, Error> {
        Ok(InputSource { table: self.input()?.table, connected: self.connected.clone() })
    }
}

/// A worker's view of IVRInput. Client::drop takes the same lock before Cleanup.
pub struct InputSource {
    table: *const usize,
    connected: std::sync::Arc<std::sync::Mutex<bool>>,
}

// SAFETY: OpenVR's resolved tables may be called on a worker. The lock fences lifetime,
// and the short-lived Input cannot escape the callback or be sent to another thread.
unsafe impl Send for InputSource {}

impl InputSource {
    pub fn with_input(&mut self, f: impl FnOnce(Input<'_>)) {
        let Ok(live) = self.connected.lock() else { return };
        if *live {
            f(Input { table: self.table, _connected: &self.connected });
        }
    }
}
/// An `EVRInputError` (0 is none).
fn result(code: i32) -> Result<(), i32> {
    if code == 0 {
        Ok(())
    } else {
        Err(code)
    }
}

fn c(text: &str) -> Result<CString, i32> {
    CString::new(text).map_err(|_| 1)
}

impl Input<'_> {
    /// Loads the action manifest at `path` (absolute). Once per process.
    pub fn set_action_manifest(&self, path: &Path) -> Result<(), i32> {
        type F = unsafe extern "system" fn(*const std::ffi::c_char) -> i32;
        let path = c(&path.to_string_lossy())?;
        // SAFETY: IVRInput_011 entry 0 is SetActionManifestPath; NUL-terminated path.
        result(unsafe { entry::<F>(self.table, 0)(path.as_ptr()) })
    }

    pub fn action_set(&self, name: &str) -> Result<ActionSetHandle, i32> {
        type F = unsafe extern "system" fn(*const std::ffi::c_char, *mut u64) -> i32;
        let name = c(name)?;
        let mut handle = 0;
        // SAFETY: entry 1 is GetActionSetHandle.
        result(unsafe { entry::<F>(self.table, 1)(name.as_ptr(), &mut handle) })?;
        Ok(handle)
    }

    pub fn action(&self, name: &str) -> Result<ActionHandle, i32> {
        type F = unsafe extern "system" fn(*const std::ffi::c_char, *mut u64) -> i32;
        let name = c(name)?;
        let mut handle = 0;
        // SAFETY: entry 2 is GetActionHandle.
        result(unsafe { entry::<F>(self.table, 2)(name.as_ptr(), &mut handle) })?;
        Ok(handle)
    }

    /// A device path's handle (`/user/hand/left`), for a set restricted to it.
    pub fn input_source(&self, path: &str) -> Result<InputSourceHandle, i32> {
        type F = unsafe extern "system" fn(*const std::ffi::c_char, *mut u64) -> i32;
        let path = c(path)?;
        let mut handle = 0;
        // SAFETY: entry 3 is GetInputSourceHandle.
        result(unsafe { entry::<F>(self.table, 3)(path.as_ptr(), &mut handle) })?;
        Ok(handle)
    }

    /// Reads the actions of `set` for this frame (call before reading them).
    pub fn update(&self, set: ActionSetHandle) -> Result<(), i32> {
        self.update_sets(&[set])
    }

    /// Reads the actions of every set in `sets` for this frame (once a frame, all of them together).
    pub fn update_sets(&self, sets: &[ActionSetHandle]) -> Result<(), i32> {
        let sets: Vec<ActiveSet> = sets.iter().map(|&set| ActiveSet { set, ..Default::default() }).collect();
        self.update_active(&sets)
    }

    /// Read the runtime's resolved sources, including bindings reloaded since startup.
    /// No action paths from a user's file are trusted as evidence of what SteamVR loaded.
    pub fn binding_sources(&self, action: ActionHandle) -> Result<Vec<(String, String)>, i32> {
        // InputBindingInfo_t, openvr_capi.h v2.15.6 (IVRInput_011).
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct Binding {
            device: [u8; 128],
            input: [u8; 128],
            mode: [u8; 128],
            slot: [u8; 128],
            kind: [u8; 32],
        }
        type F = unsafe extern "system" fn(u64, *mut Binding, u32, u32, *mut u32) -> i32;
        let mut rows = [Binding { device: [0; 128], input: [0; 128], mode: [0; 128], slot: [0; 128], kind: [0; 32] }; 8];
        let mut count = 0;
        // SAFETY: IVRInput_011 entry 27 is GetActionBindingInfo. The buffer
        // has exactly the reported capacity and all strings are read within it.
        result(unsafe {
            entry::<F>(self.table, 27)(action, rows.as_mut_ptr(), std::mem::size_of::<Binding>() as u32, rows.len() as u32, &mut count)
        })?;
        let string = |v: &[u8]| String::from_utf8_lossy(v.split(|&b| b == 0).next().unwrap_or_default()).into_owned();
        Ok(rows.get(..count as usize).ok_or(14)?.iter().map(|b| (string(&b.device), string(&b.input))).collect())
    }

    /// The same with each set's device and priority. A caller returning all
    /// overrides must submit a real neutral set. An empty slice does nothing.
    pub fn update_active(&self, sets: &[ActiveSet]) -> Result<(), i32> {
        type F = unsafe extern "system" fn(*mut ActiveActionSet, u32, u32) -> i32;
        if sets.is_empty() {
            return Ok(());
        }
        // A few sets each frame: on the stack.
        let mut few = [ActiveActionSet::default(); 8];
        let mut many = Vec::new();
        let active: &mut [ActiveActionSet] = if sets.len() <= few.len() {
            &mut few[..sets.len()]
        } else {
            many.resize(sets.len(), ActiveActionSet::default());
            &mut many
        };
        for (a, s) in active.iter_mut().zip(sets) {
            a.action_set = s.set;
            a.restricted_to_device = s.device;
            a.priority = s.priority;
        }
        // SAFETY: entry 4 is UpdateActionState; `active.len()` sets of the given size.
        result(unsafe { entry::<F>(self.table, 4)(active.as_mut_ptr(), std::mem::size_of::<ActiveActionSet>() as u32, active.len() as u32) })
    }

    pub fn digital(&self, action: ActionHandle) -> Result<DigitalData, i32> {
        self.digital_for(action, 0)
    }

    /// The same snapshot, restricted to one input device path (zero means any).
    pub fn digital_for(&self, action: ActionHandle, source: InputSourceHandle) -> Result<DigitalData, i32> {
        type F = unsafe extern "system" fn(u64, *mut DigitalData, u32, u64) -> i32;
        let mut data = DigitalData::default();
        // SAFETY: entry 5 is GetDigitalActionData; source is a VRInputValueHandle_t.
        result(unsafe { entry::<F>(self.table, 5)(action, &mut data, std::mem::size_of::<DigitalData>() as u32, source) })?;
        Ok(data)
    }

    pub fn analog(&self, action: ActionHandle) -> Result<AnalogData, i32> {
        type F = unsafe extern "system" fn(u64, *mut AnalogData, u32, u64) -> i32;
        let mut data = AnalogData::default();
        // SAFETY: entry 6 is GetAnalogActionData; no device restriction.
        result(unsafe { entry::<F>(self.table, 6)(action, &mut data, std::mem::size_of::<AnalogData>() as u32, 0) })?;
        Ok(data)
    }

    /// A pose action (a controller's tip, its grip) in `universe` as SteamVR predicts it `seconds` from now.
    pub fn pose(&self, action: ActionHandle, universe: crate::Universe, seconds: f32) -> Result<PoseData, i32> {
        type F = unsafe extern "system" fn(u64, i32, f32, *mut PoseData, u32, u64) -> i32;
        let mut data = PoseData::default();
        // SAFETY: entry 7 is GetPoseActionDataRelativeToNow (after GetAnalogActionData 6); no device restriction.
        result(unsafe { entry::<F>(self.table, 7)(action, universe as i32, seconds, &mut data, std::mem::size_of::<PoseData>() as u32, 0) })?;
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn layouts_match_openvr() {
        assert_eq!(std::mem::size_of::<super::ActiveActionSet>(), 32);
        assert_eq!(std::mem::size_of::<super::AnalogData>(), 48);
        assert_eq!(std::mem::offset_of!(super::AnalogData, x), 16);
        assert_eq!(std::mem::size_of::<super::DigitalData>(), 24);
        assert_eq!(std::mem::offset_of!(super::DigitalData, state), 16);
        assert_eq!(std::mem::offset_of!(super::DigitalData, changed), 17);
        assert_eq!(std::mem::offset_of!(super::DigitalData, update_time), 20);
        assert_eq!(std::mem::size_of::<super::PoseData>(), 96);
        assert_eq!(std::mem::offset_of!(super::PoseData, active_origin), 8);
        assert_eq!(std::mem::offset_of!(super::PoseData, pose), 16);
    }
}
