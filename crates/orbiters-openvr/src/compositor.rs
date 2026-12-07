//! `IVRCompositor_029`: the scene application's frame timing, as the compositor saw it (layouts from Valve's public
//! `openvr_capi.h`).

use crate::{entry, Client, Error, Pose};
use std::ffi::c_void;

pub const COMPOSITOR_VERSION: &str = "IVRCompositor_029";

/// The left or right eye's picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eye {
    Left = 0,
    Right = 1,
}

/// `Compositor_FrameTiming` (192 bytes; 188 on Linux, where Valve's header packs it to 4): one frame of the scene application.
#[derive(Clone, Copy, Debug, Default)]
#[cfg_attr(not(target_os = "linux"), repr(C))]
#[cfg_attr(target_os = "linux", repr(C, packed(4)))]
pub struct FrameTiming {
    pub size: u32,
    pub frame_index: u32,
    pub num_frame_presents: u32,
    pub num_mis_presented: u32,
    pub num_dropped_frames: u32,
    pub reprojection_flags: u32,
    pub system_time_s: f64,
    pub pre_submit_gpu_ms: f32,
    pub post_submit_gpu_ms: f32,
    pub total_render_gpu_ms: f32,
    pub compositor_render_gpu_ms: f32,
    pub compositor_render_cpu_ms: f32,
    pub compositor_idle_cpu_ms: f32,
    /// Time between the scene application's last two frames: its frame rate is `1000 / client_frame_interval_ms`.
    pub client_frame_interval_ms: f32,
    pub present_call_cpu_ms: f32,
    pub wait_for_present_cpu_ms: f32,
    pub submit_frame_ms: f32,
    pub wait_get_poses_called_ms: f32,
    pub new_poses_ready_ms: f32,
    pub new_frame_ready_ms: f32,
    pub compositor_update_start_ms: f32,
    pub compositor_update_end_ms: f32,
    pub compositor_render_start_ms: f32,
    pub hmd_pose: Pose,
    pub num_vsyncs_ready_for_use: u32,
    pub num_vsyncs_to_first_view: u32,
    pub transfer_latency_ms: f32,
}

pub struct Compositor<'a> {
    table: *const usize,
    _client: &'a Client,
}

impl Client {
    pub fn compositor(&self) -> Result<Compositor<'_>, Error> {
        Ok(Compositor { table: self.table(&self.compositor_table, COMPOSITOR_VERSION)?, _client: self })
    }
}

/// What reads an eye's picture from another thread than the client's. Whoever makes one keeps the client alive until it is dropped.
#[derive(Clone, Copy, Debug)]
pub struct MirrorSource {
    table: *const usize,
}

// SAFETY: only the table's address, of a process-wide interface; GetMirrorTextureD3D11 is called from other threads by every mirror reader.
unsafe impl Send for MirrorSource {}

impl MirrorSource {
    #[cfg(test)]
    pub(crate) fn test_table(table:*const usize) -> Self {Self {table}}

    /// Latest compositor frame, for rejecting eye reads that straddle a frame boundary.
    pub fn frame_index(&self) -> Option<u32> {
        type F = unsafe extern "system" fn(*mut FrameTiming, u32) -> bool;
        let mut timing=FrameTiming { size:std::mem::size_of::<FrameTiming>() as u32,..Default::default() };
        // SAFETY: IVRCompositor_029 entry 10 is GetFrameTiming. The caller retains the live Client.
        unsafe { entry::<F>(self.table,10)(&mut timing,0) }.then_some(timing.frame_index)
    }

    /// The latest compositor frame's timing, with the head pose the scene application drew it with (`hmd_pose`).
    pub fn frame_timing(&self) -> Option<FrameTiming> {
        type F = unsafe extern "system" fn(*mut FrameTiming, u32) -> bool;
        let mut timing = FrameTiming { size: std::mem::size_of::<FrameTiming>() as u32, ..Default::default() };
        // SAFETY: IVRCompositor_029 entry 10 is GetFrameTiming. The caller retains the live Client.
        unsafe { entry::<F>(self.table, 10)(&mut timing, 0) }.then_some(timing)
    }

    /// The timing of compositor frame `index`, among the last few: a picture read a frame late is still dated by the head it was drawn with.
    pub fn frame_timing_of(&self, index: u32) -> Option<FrameTiming> {
        type F = unsafe extern "system" fn(*mut FrameTiming, u32) -> u32;
        let mut out = [FrameTiming { size: std::mem::size_of::<FrameTiming>() as u32, ..Default::default() }; 4];
        // SAFETY: IVRCompositor_029 entry 11 is GetFrameTimings; each entry's m_nSize is set. The caller retains the live Client.
        let n = unsafe { entry::<F>(self.table, 11)(out.as_mut_ptr(), out.len() as u32) } as usize;
        out[..n.min(out.len())].iter().rev().find(|t| t.frame_index == index).copied()
    }
    /// See [`Compositor::mirror_d3d11`].
    ///
    /// # Safety
    /// `device` is a live `ID3D11Device*` on the headset's GPU, and the client this came from is alive.
    pub unsafe fn mirror_d3d11(&self, eye: Eye, device: *mut c_void) -> Result<*mut c_void, i32> {
        type F = unsafe extern "system" fn(i32, *mut c_void, *mut *mut c_void) -> i32;
        let mut view = std::ptr::null_mut();
        // SAFETY: IVRCompositor_029 entry 35 is GetMirrorTextureD3D11 (two entries past _027's, as every entry from
        // GetFrameTimings on); the out parameter is valid.
        let error = unsafe { entry::<F>(self.table, 35)(eye as i32, device, &mut view) };
        if error == 0 && !view.is_null() {
            Ok(view)
        } else {
            Err(error)
        }
    }

    /// # Safety
    /// `view` came from [`MirrorSource::mirror_d3d11`] and is not used after.
    pub unsafe fn release_mirror_d3d11(&self, view: *mut c_void) {
        type F = unsafe extern "system" fn(*mut c_void);
        // SAFETY: entry 36 is ReleaseMirrorTextureD3D11, given a view GetMirrorTextureD3D11 returned.
        unsafe { entry::<F>(self.table, 36)(view) }
    }
}

impl Compositor<'_> {
    /// The controller pose returned to the scene renderer, its prediction ID, and the
    /// transform from that tracking space to standing. Never advances the compositor.
    pub fn render_hand(&self, device: u32) -> Option<(u32, crate::Matrix34, crate::Matrix34)> {
        // SAFETY: this client owns both versioned tables for the duration of the read.
        unsafe { Self::read_render_hand(self.table, self._client.system, device) }
    }

    /// Both pointers must name the live IVRCompositor_029 and IVRSystem_026 tables.
    unsafe fn read_render_hand(compositor: *const usize, system: *const usize, device: u32) -> Option<(u32, crate::Matrix34, crate::Matrix34)> {
        type Space = unsafe extern "system" fn() -> i32;
        type Ids = unsafe extern "system" fn(*mut u32, *mut u32) -> i32;
        type LastPose = unsafe extern "system" fn(u32, *mut Pose, *mut Pose) -> i32;
        type ToStanding = unsafe extern "system" fn() -> crate::Matrix34;
        // SAFETY: IVRCompositor_029 entries 1, 4 and 51 are GetTrackingSpace,
        // GetLastPoseForTrackedDeviceIndex and GetLastPosePredictionIDs. Both ID
        // outputs are valid; OpenVR accepts null for the unused gameplay pose.
        unsafe {
            let space: Space = entry(compositor, 1);
            let ids: Ids = entry(compositor, 51);
            let last: LastPose = entry(compositor, 4);
            let (mut before, mut after, mut game) = (0, 0, 0);
            let mut hand = Pose::default();
            let origin = space();
            if ids(&mut before, &mut game) != 0
                || last(device, &mut hand, std::ptr::null_mut()) != 0
                || !hand.pose_is_valid || !hand.device_is_connected || hand.tracking_result != 200
            {
                return None;
            }
            // IVRSystem_026 entries 13 and 14 convert seated and raw to standing.
            let standing = match origin {
                0 => entry::<ToStanding>(system, 13)(),
                1 => crate::Matrix34::IDENTITY,
                2 => entry::<ToStanding>(system, 14)(),
                _ => return None,
            };
            (ids(&mut after, &mut game) == 0 && before == after && origin == space())
                .then_some((after, standing, hand.device_to_absolute))
        }
    }

    /// For reading eyes' pictures on a thread of their own.
    pub fn mirror_source(&self) -> MirrorSource {
        MirrorSource { table: self.table }
    }

    /// The last frames (oldest first), at most `out.len()`; how many were filled.
    pub fn frame_timings(&self, out: &mut [FrameTiming]) -> usize {
        type F = unsafe extern "system" fn(*mut FrameTiming, u32) -> u32;
        for t in out.iter_mut() {
            t.size = std::mem::size_of::<FrameTiming>() as u32;
        }
        // SAFETY: IVRCompositor_029 entry 11 is GetFrameTimings; each entry's m_nSize is set.
        let n = unsafe { entry::<F>(self.table, 11)(out.as_mut_ptr(), out.len() as u32) };
        (n as usize).min(out.len())
    }

    /// The process id of the application that has the scene focus (0 for none).
    pub fn scene_focus_process(&self) -> u32 {
        type F = unsafe extern "system" fn() -> u32;
        // SAFETY: entry 24 is GetCurrentSceneFocusProcess.
        unsafe { entry::<F>(self.table, 24)() }
    }

    /// The scene application shows a loading screen.
    pub fn is_scene_loading(&self) -> bool {
        type F = unsafe extern "system" fn() -> bool;
        // SAFETY: entry 47 is IsCurrentSceneFocusAppLoading.
        unsafe { entry::<F>(self.table, 47)() }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn camera_render_hand_requires_one_prediction_and_the_right_origin() {
        use crate::{Matrix34, Pose};
        use std::cell::Cell;
        thread_local! {
            static ORIGIN: Cell<i32> = const { Cell::new(1) };
            static SEQUENCE: Cell<u32> = const { Cell::new(0) };
        }
        unsafe extern "system" fn origin() -> i32 { ORIGIN.get() }
        unsafe extern "system" fn ids(render: *mut u32, game: *mut u32) -> i32 {
            let n = SEQUENCE.get();
            if n > 0 { SEQUENCE.set(n + 1); }
            unsafe { *render = 40 + n; *game = 42; }
            0
        }
        unsafe extern "system" fn hand(device: u32, render: *mut Pose, game: *mut Pose) -> i32 {
            if !game.is_null() || device > 2 { return 1; }
            unsafe {
                (*render).device_to_absolute = Matrix34::IDENTITY;
                (*render).device_to_absolute.m[1][3] = 1.5;
                (*render).pose_is_valid = device == 1;
                (*render).device_is_connected = true;
                (*render).tracking_result = 200;
            }
            0
        }
        unsafe extern "system" fn seated() -> Matrix34 {
            let mut m = Matrix34::IDENTITY;
            m.m[0][3] = 0.8;
            m
        }
        unsafe extern "system" fn raw() -> Matrix34 {
            let mut m = Matrix34::IDENTITY;
            m.m[0][3] = -1.2;
            m
        }
        let mut compositor = [0usize; 52];
        compositor[1] = origin as *const () as usize;
        compositor[4] = hand as *const () as usize;
        compositor[51] = ids as *const () as usize;
        let mut system = [0usize; 15];
        system[13] = seated as *const () as usize;
        system[14] = raw as *const () as usize;
        // SAFETY: all entries used by this read point to the matching signatures above.
        let read = |d| unsafe { super::Compositor::read_render_hand(compositor.as_ptr(), system.as_ptr(), d) };
        for (origin, x) in [(0, 0.8), (1, 0.0), (2, -1.2)] {
            ORIGIN.set(origin);
            let (id, to_standing, hand) = read(1).unwrap();
            assert_eq!((id, to_standing.m[0][3], hand.m[1][3]), (40, x, 1.5));
        }
        assert!(read(2).is_none());
        assert!(read(3).is_none());
        SEQUENCE.set(1);
        assert!(read(1).is_none());
    }

    #[test]
    fn mirror_frame_index_uses_the_sized_timing_record() {
        unsafe extern "system" fn timing(out:*mut super::FrameTiming, ago:u32)->bool {
            assert_eq!(ago,0);
            // SAFETY: frame_index supplies a valid initialized timing record.
            unsafe { assert_eq!((*out).size,std::mem::size_of::<super::FrameTiming>() as u32); (*out).frame_index=77; }
            true
        }
        let mut table=[0usize;11]; table[10]=timing as *const () as usize;
        let source=super::MirrorSource { table:table.as_ptr() };
        assert_eq!(source.frame_index(),Some(77));
    }
    #[test]
    fn frame_timing_matches_openvr() {
        use super::FrameTiming;
        // Linux's, from a program compiled there with Valve's openvr.h (2026-11-24).
        assert_eq!(std::mem::size_of::<FrameTiming>(), if cfg!(target_os = "linux") { 188 } else { 192 });
        assert_eq!(std::mem::offset_of!(FrameTiming, system_time_s), 24);
        assert_eq!(std::mem::offset_of!(FrameTiming, hmd_pose), 96);
        assert_eq!(std::mem::offset_of!(FrameTiming, num_vsyncs_ready_for_use), 176);
        assert_eq!(std::mem::offset_of!(super::FrameTiming, system_time_s), 24);
        assert_eq!(std::mem::offset_of!(super::FrameTiming, client_frame_interval_ms), 56);
        assert_eq!(std::mem::offset_of!(super::FrameTiming, hmd_pose), 96);
        assert_eq!(std::mem::offset_of!(super::FrameTiming, transfer_latency_ms), 184);
    }
}
