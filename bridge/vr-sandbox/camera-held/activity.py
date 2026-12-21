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
LEVELS = {-1: 'unknown', 0: 'idle', 1: 'in use', 2: 'in use, timed out', 3: 'standby', 4: 'idle, timed out'}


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
