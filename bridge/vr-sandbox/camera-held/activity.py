"""SteamVR's own reading of whether the headset is in use (EDeviceActivityLevel of device 0), with no VRChat and no test app:
a Background client through SteamVR's openvr_api.dll (never starts SteamVR; fails when it does not run).

The test app pauses when SteamVR ends the user interaction (TRACKED_DEVICE_USER_INTERACTION_ENDED, level 2); the app only logs
it once VRChat runs, so the dry run asks SteamVR directly. Table layout as crates/orbiters-openvr (IVRSystem_026, entry 16).
"""
import ctypes
import time
from pathlib import Path

DLL = Path(r'C:\Program Files (x86)\Steam\steamapps\common\SteamVR\bin\win64\openvr_api.dll')
SYSTEM = b'FnTable:IVRSystem_026'
ACTIVITY_ENTRY = 16
COMPOSITOR = b'FnTable:IVRCompositor_029'
TIMINGS_ENTRY = 11   # GetFrameTimings (crates/orbiters-openvr compositor.rs)
LEVELS = {-1: 'unknown', 0: 'idle', 1: 'in use', 2: 'in use, timed out', 3: 'standby', 4: 'idle, timed out'}


class Pose(ctypes.Structure):
    _fields_ = [('m', ctypes.c_float * 12), ('vel', ctypes.c_float * 3), ('ang', ctypes.c_float * 3), ('result', ctypes.c_int),
                ('valid', ctypes.c_bool), ('connected', ctypes.c_bool)]


class FrameTiming(ctypes.Structure):
    """Compositor_FrameTiming (openvr_capi.h), as crates/orbiters-openvr compositor.rs."""
    _fields_ = [('size', ctypes.c_uint32), ('frame_index', ctypes.c_uint32), ('num_frame_presents', ctypes.c_uint32),
                ('num_mis_presented', ctypes.c_uint32), ('num_dropped_frames', ctypes.c_uint32), ('reprojection_flags', ctypes.c_uint32),
                ('system_time_s', ctypes.c_double)] + [(n, ctypes.c_float) for n in (
                    'pre_submit_gpu_ms', 'post_submit_gpu_ms', 'total_render_gpu_ms', 'compositor_render_gpu_ms', 'compositor_render_cpu_ms',
                    'compositor_idle_cpu_ms', 'client_frame_interval_ms', 'present_call_cpu_ms', 'wait_for_present_cpu_ms', 'submit_frame_ms',
                    'wait_get_poses_called_ms', 'new_poses_ready_ms', 'new_frame_ready_ms', 'compositor_update_start_ms',
                    'compositor_update_end_ms', 'compositor_render_start_ms')] + [
                ('hmd_pose', Pose), ('num_vsyncs_ready_for_use', ctypes.c_uint32), ('num_vsyncs_to_first_view', ctypes.c_uint32),
                ('transfer_latency_ms', ctypes.c_float)]


def new_frame_rate(timings, now_s, window_s=2.0):
    """VRChat's new frames a second over the last `window_s` of compositor frames: a frame presented for the first time
    SteamVR keeps one record per frame of the scene application, so every record is a new frame."""
    recent = [t for t in timings if t[0] > now_s - window_s]
    if len(recent) < 10:
        return None
    span = recent[-1][0] - recent[0][0]
    if span <= 0.5:
        return None
    # One record per VRChat frame (its presents: the vsyncs it was shown on), 2026-12-21 after launch 5.
    return (len(recent) - 1) / span


class Activity:
    def __init__(self, dll=DLL):
        self.lib = ctypes.WinDLL(str(dll))
        err = ctypes.c_int(0)
        self.lib.VR_InitInternal2.restype = ctypes.c_uint32
        self.lib.VR_InitInternal2.argtypes = [ctypes.POINTER(ctypes.c_int), ctypes.c_int, ctypes.c_char_p]
        self.lib.VR_InitInternal2(ctypes.byref(err), 3, None)   # VRApplication_Background
        if err.value:
            raise RuntimeError(f'VR_Init error {err.value}')
        self.lib.VR_GetGenericInterface.restype = ctypes.c_void_p
        self.lib.VR_GetGenericInterface.argtypes = [ctypes.c_char_p, ctypes.POINTER(ctypes.c_int)]
        table = self.lib.VR_GetGenericInterface(SYSTEM, ctypes.byref(err))
        if err.value or not table:
            self.close()
            raise RuntimeError(f'no {SYSTEM.decode()} (error {err.value})')
        fn = ctypes.cast(table, ctypes.POINTER(ctypes.c_void_p))[ACTIVITY_ENTRY]
        self._level = ctypes.WINFUNCTYPE(ctypes.c_int, ctypes.c_uint32)(fn)

    def compositor(self):
        err = ctypes.c_int(0)
        table = self.lib.VR_GetGenericInterface(COMPOSITOR, ctypes.byref(err))
        if err.value or not table:
            raise RuntimeError(f'no {COMPOSITOR.decode()} (error {err.value})')
        fn = ctypes.cast(table, ctypes.POINTER(ctypes.c_void_p))[TIMINGS_ENTRY]
        self._timings = ctypes.WINFUNCTYPE(ctypes.c_uint32, ctypes.POINTER(FrameTiming), ctypes.c_uint32)(fn)
        self._buf = (FrameTiming * 128)()
        for t in self._buf:
            t.size = ctypes.sizeof(FrameTiming)
        return self

    def timings(self):
        """The compositor's last frames (oldest first), as SteamVR saw the scene application (VRChat)."""
        for t in self._buf:
            t.size = ctypes.sizeof(FrameTiming)
        n = self._timings(self._buf, len(self._buf))
        return [(t.system_time_s, t.frame_index, t.num_frame_presents, t.total_render_gpu_ms) for t in self._buf[:n]]

    def level(self, device=0):
        return self._level(device)

    def close(self):
        try:
            self.lib.VR_ShutdownInternal()
        except Exception:
            pass


if __name__ == '__main__':
    a = Activity()
    for _ in range(int(__import__('sys').argv[1]) if len(__import__('sys').argv) > 1 else 1):
        v = a.level()
        print(time.strftime('%H:%M:%S'), v, LEVELS.get(v, '?'), flush=True)
        time.sleep(1)
    a.close()
