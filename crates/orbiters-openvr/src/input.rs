//! `IVRInput_011`: actions an overlay application reads alongside the scene application (layouts from Valve's public
//! `openvr_capi.h`). The actions and their default bindings come from an action manifest (a JSON file).

use crate::session::{For, Session};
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

/// `InputSkeletalActionData_t` (16 bytes).
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
struct SkeletalData {
    active: bool,
    active_origin: u64,
}

/// `VRBoneTransform_t` (32 bytes): a bone in the space of its skeleton's root, metres; its turn w, x, y, z.
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
struct Bone {
    position: [f32; 4],
    turn: [f32; 4],
}

/// The bones of SteamVR's hand, and the one at the index finger's very tip.
const HAND_BONES: usize = 31;
const INDEX_TIP: usize = 10;

pub struct Input<'a> {
    table: *const usize,
    _connected: &'a Session,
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
    connected: std::sync::Arc<Session>,
}

// SAFETY: OpenVR's resolved tables may be called on a worker. The lock fences lifetime,
// and the short-lived Input cannot escape the callback or be sent to another thread.
unsafe impl Send for InputSource {}

impl InputSource {
    pub fn with_input(&mut self, f: impl FnOnce(Input<'_>)) {
        let Some(_inside) = self.connected.enter(For::Buttons) else { return };
        f(Input { table: self.table, _connected: &self.connected });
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

    /// SteamVR's page of `app`'s bindings, in the headset's dashboard or in a window on the desktop.
    pub fn open_binding_ui(&self, app: &std::ffi::CStr, on_desktop: bool) -> Result<(), i32> {
        type F = unsafe extern "system" fn(*const std::ffi::c_char, u64, u64, bool) -> i32;
        // SAFETY: entry 32 is OpenBindingUI (IVRInput_011); no action set and no device: the whole of the controllers in use.
        result(unsafe { entry::<F>(self.table, 32)(app.as_ptr(), 0, 0, on_desktop) })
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

    /// The same with each set's device and priority. What it asks holds only until the next call, and SteamVR forgets
    /// it when this process goes: nothing here can stay blocked after a crash.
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

    /// Where the tip of a hand's index finger is, by its skeleton action, in `universe` as SteamVR predicts it `seconds` from now: on a controller as
    /// its driver has the hand on it, without one as the hand is seen. None where there is no skeleton (not bound, or a driver that gives none).
    pub fn index_tip(&self, action: ActionHandle, universe: crate::Universe, seconds: f32) -> Option<[f32; 3]> {
        type Active = unsafe extern "system" fn(u64, *mut SkeletalData, u32) -> i32;
        type Bones = unsafe extern "system" fn(u64, i32, i32, *mut Bone, u32) -> i32;
        let mut data = SkeletalData::default();
        // SAFETY: entry 9 is GetSkeletalActionData.
        result(unsafe { entry::<Active>(self.table, 9)(action, &mut data, std::mem::size_of::<SkeletalData>() as u32) }).ok()?;
        // (A skeleton action is a pose too: its root's.)
        let root = self.pose(action, universe, seconds).ok().filter(|p| data.active && p.active && p.pose.pose_is_valid)?.pose.device_to_absolute.m;
        let mut bones = [Bone::default(); HAND_BONES];
        // SAFETY: entry 19 is GetSkeletalBoneData (IVRInput_011), in the root's space (0) and with the controller in the hand (0); 31 bones.
        result(unsafe { entry::<Bones>(self.table, 19)(action, 0, 0, bones.as_mut_ptr(), HAND_BONES as u32) }).ok()?;
        let [x, y, z, _] = bones[INDEX_TIP].position;
        // (All at the root: a driver that has not said anything yet.)
        ([x, y, z].iter().all(|v| v.is_finite()) && x.hypot(y).hypot(z) > 0.01).then(|| std::array::from_fn(|i| root[i][0] * x + root[i][1] * y + root[i][2] * z + root[i][3]))
    }

    /// A short buzz of the controller `action` is bound to.
    pub fn buzz(&self, action: ActionHandle, seconds: f32, hertz: f32, strength: f32) -> Result<(), i32> {
        type F = unsafe extern "system" fn(u64, f32, f32, f32, f32, u64) -> i32;
        // SAFETY: entry 23 is TriggerHapticVibrationAction (IVRInput_011); from now, no device restriction.
        result(unsafe { entry::<F>(self.table, 23)(action, 0.0, seconds, hertz, strength, 0) })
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
        assert_eq!(std::mem::size_of::<super::SkeletalData>(), 16);
        assert_eq!(std::mem::size_of::<super::Bone>(), 32);
        assert_eq!(std::mem::size_of::<super::PoseData>(), 96);
        assert_eq!(std::mem::offset_of!(super::PoseData, active_origin), 8);
        assert_eq!(std::mem::offset_of!(super::PoseData, pose), 16);
    }
}
