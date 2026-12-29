"""Runs a command, and all it starts, on a Windows desktop nobody sees: tests that open the app's real window while somebody works.
py scripts/on-hidden-desktop.py <program> [arguments]
"""
import ctypes as C, subprocess, sys
from ctypes import wintypes as W

u, k = C.WinDLL('user32', use_last_error=True), C.WinDLL('kernel32', use_last_error=True)
u.CreateDesktopW.restype = W.HANDLE
u.CreateDesktopW.argtypes = [W.LPCWSTR, C.c_void_p, C.c_void_p, W.DWORD, W.DWORD, C.c_void_p]
desktop = u.CreateDesktopW('OrbitersTests', None, None, 0, 0x10000000, None)
assert desktop, C.get_last_error()


class StartupInfo(C.Structure):
    _fields_ = [('cb', W.DWORD), ('r', W.LPWSTR), ('desktop', W.LPWSTR), ('title', W.LPWSTR)] + [(n, W.DWORD) for n in 'x y w h cx cy fill flags'.split()] + [('show', W.WORD), ('r2', W.WORD), ('p', C.c_void_p), ('i', W.HANDLE), ('o', W.HANDLE), ('e', W.HANDLE)]


class ProcessInfo(C.Structure):
    _fields_ = [('process', W.HANDLE), ('thread', W.HANDLE), ('pid', W.DWORD), ('tid', W.DWORD)]


k.GetStdHandle.restype = W.HANDLE
si, pi = StartupInfo(), ProcessInfo()
si.cb, si.desktop, si.flags = C.sizeof(StartupInfo), 'WinSta0\\OrbitersTests', 0x100
si.i, si.o, si.e = (k.GetStdHandle(n) for n in (-10 & 0xFFFFFFFF, -11 & 0xFFFFFFFF, -12 & 0xFFFFFFFF))
for h in (si.i, si.o, si.e):
    k.SetHandleInformation(W.HANDLE(h), 1, 1)
line = C.create_unicode_buffer(subprocess.list2cmdline(sys.argv[1:]))
assert k.CreateProcessW(None, line, None, None, True, 0, None, None, C.byref(si), C.byref(pi)), C.get_last_error()
k.WaitForSingleObject(pi.process, 0xFFFFFFFF)
code = W.DWORD()
k.GetExitCodeProcess(pi.process, C.byref(code))
sys.exit(code.value)
