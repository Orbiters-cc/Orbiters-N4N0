//! Lining tracking systems up end to end over the real FFI, as `ffi_walk.rs` does for the walk, in a process of its own: fake
//! SteamVR objects, the provider `HmdDriverFactory` returns, the overlay's real `SpaceLink`.
#![cfg(target_os = "windows")]

use driver_orbiters_smooth::openvr::{DriverPose, GetGenericInterfaceFn, Object, PoseUpdatedFn, Quaternion};
use driver_orbiters_smooth::HmdDriverFactory;
use orbiters_smooth::calibrate::{exp, length, Rigid};
use orbiters_smooth::space::SpaceLink;
use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::sync::atomic::AtomicPtr;

static LAST_POSE: Mutex<Option<(u32, DriverPose)>> = Mutex::new(None);

#[repr(C)]
struct HostVtable {
    tracked_device_added: extern "system" fn(*mut c_void, *const c_char, i32, *mut c_void) -> bool,
    // The test host allows this callback to be replaced during its lifetime.
    pose_updated: AtomicPtr<c_void>,
}

extern "system" fn host_tracked_device_added(_this: *mut c_void, _serial: *const c_char, _class: i32, _driver: *mut c_void) -> bool {
    true
}

extern "system" fn host_pose_updated(_this: *mut c_void, device: u32, pose: *const DriverPose, _size: u32) {
    // SAFETY: the driver passes a readable `DriverPose` of the right size.
    let pose = unsafe { *pose };
    *LAST_POSE.lock().unwrap() = Some((device, pose));
}

static HOST_VTABLE: HostVtable = HostVtable { tracked_device_added: host_tracked_device_added, pose_updated: AtomicPtr::new(host_pose_updated as *mut c_void) };

#[repr(C)]
struct ContextVtable {
    get_generic_interface: GetGenericInterfaceFn,
}

extern "system" fn context_get_generic_interface(_this: *mut c_void, version: *const c_char, _error: *mut i32) -> *mut c_void {
    // SAFETY: a NUL-terminated version string.
    match unsafe { CStr::from_ptr(version) }.to_str() {
        Ok("IVRServerDriverHost_006") => &HOST_OBJECT as *const _ as *mut c_void,
        _ => std::ptr::null_mut(),
    }
}

static CONTEXT_VTABLE: ContextVtable = ContextVtable { get_generic_interface: context_get_generic_interface };
static HOST_OBJECT: Object<HostVtable> = Object { vtable: &HOST_VTABLE };
static CONTEXT_OBJECT: Object<ContextVtable> = Object { vtable: &CONTEXT_VTABLE };

#[repr(C)]
struct ProviderVtable {
    init: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    cleanup: unsafe extern "system" fn(*mut c_void),
    get_interface_versions: unsafe extern "system" fn(*mut c_void) -> *const *const c_char,
    run_frame: unsafe extern "system" fn(*mut c_void),
    should_block_standby_mode: unsafe extern "system" fn(*mut c_void) -> bool,
    enter_standby: unsafe extern "system" fn(*mut c_void),
    leave_standby: unsafe extern "system" fn(*mut c_void),
}

fn host_pose_entry() -> usize {
    HOST_VTABLE.pose_updated.load(Ordering::Acquire) as usize
}

fn send_pose(device: u32, pose: DriverPose) -> DriverPose {
    // SAFETY: slot 1 of the live host table, called with the host as `this` and a real pose.
    unsafe {
        let call: PoseUpdatedFn = std::mem::transmute::<usize, PoseUpdatedFn>(host_pose_entry());
        call(&HOST_OBJECT as *const _ as *mut c_void, device, &pose, std::mem::size_of::<DriverPose>() as u32);
    }
    LAST_POSE.lock().unwrap().unwrap().1
}

#[test]
fn the_second_system_moves_and_comes_back_whatever_happens_to_the_overlay() {
    let name = format!(r"Local\OrbitersSpaceFfiTest-{}", std::process::id());
    driver_orbiters_smooth::use_control_name_for_tests(&format!("{name}-control"));
    driver_orbiters_smooth::use_space_name_for_tests(&name);
    let link = SpaceLink::open_named(&name).expect("the overlay's side");
    let provider = unsafe { HmdDriverFactory(c"IServerTrackedDeviceProvider_004".as_ptr(), std::ptr::null_mut()) };
    assert!(!provider.is_null());
    // SAFETY: `provider` points at an object whose first word is its ProviderVtable.
    let vtable = unsafe { &**(provider as *const *const ProviderVtable) };
    let frame = || unsafe { (vtable.run_frame)(provider) };
    let unhooked = host_pose_entry();
    assert!(!link.driver(), "no driver yet");
    assert_eq!(unsafe { (vtable.init)(provider, &CONTEXT_OBJECT as *const _ as *mut c_void) }, 0);
    frame();
    assert!(link.driver(), "it answers, without smoothing's block even");
    assert_eq!(host_pose_entry(), unhooked, "nothing asked, nothing of SteamVR's touched");

    // Asked where devices are: it says so, and sends each pose on bit for bit.
    link.look(true);
    frame();
    assert_ne!(host_pose_entry(), unhooked);
    let pose = DriverPose::at([1.0, 1.5, 0.0], Quaternion::IDENTITY);
    assert_eq!(send_pose(5, pose), pose);
    assert_eq!(link.block().seen(5).unwrap().pose.t, [1.0, 1.5, 0.0]);
    assert!(link.block().seen(4).is_none());

    // Lined up: the devices named move, the others do not, and what it says of them stays what their system says.
    let place = Rigid { q: exp([0.0, 1.0, 0.0]), t: [2.0, 0.0, -1.0] };
    link.block().put(1 << 5, &place);
    let moved = send_pose(5, pose);
    assert_eq!(moved.vec_position, pose.vec_position);
    let is = driver_orbiters_smooth::space::raw(&moved).unwrap();
    assert!(length(std::array::from_fn(|k| is.t[k] - place.apply(pose.vec_position)[k])) < 1e-9);
    assert_eq!(send_pose(0, pose), pose);
    assert_eq!(link.block().seen(5).unwrap().pose.t, [1.0, 1.5, 0.0]);
    link.look(false);

    // Killed: the next frame finds its writer gone, and tracking is as it was.
    let me = link.block().owner_pid.swap(u32::MAX - 3, Ordering::AcqRel);
    frame();
    assert_eq!(send_pose(5, pose), pose);
    // Closed as it should be: at once, not a frame later.
    link.block().owner_pid.store(me, Ordering::Release);
    frame();
    assert_ne!(send_pose(5, pose), pose);
    drop(link);
    assert_eq!(send_pose(5, pose), pose);
    // Another overlay starts from nothing.
    let again = SpaceLink::open_named(&name).unwrap();
    frame();
    assert!(again.driver());
    assert_eq!(send_pose(5, pose), pose);
    again.block().put(1 << 5, &place);
    frame();
    assert_ne!(send_pose(5, pose), pose);
    unsafe { (vtable.cleanup)(provider) };
    assert_eq!(host_pose_entry(), unhooked, "Cleanup put the host's original back");
}
