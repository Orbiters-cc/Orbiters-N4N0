"""The start bench (batch 1230): how long Orbiters - N4N0 takes to put its window on screen, stage by stage.

    python scripts/start-bench.py --exe <folder or orbiters-desktop.exe> --out <folder> [--runs 20] [--cold 0]
        [--gpu integrated|graphics-card] [--label main] [--page Home] [--settle 2.5] [--seed <folder>] [--max-load 25]
        [--against <folder or orbiters-desktop.exe>]

Each run is a whole launch, in a sandbox of its own making under `--out` (`--page <page> --sandbox <folder>`: a sandboxed
service that opens its window as a double-click does, never the installed app, refused while VRChat or SteamVR runs):

1. the service process starts; its start trace (`orbiters_core::start_trace`) says its stages, from Windows making the
   process to `ready` (listening, the window asked for);
2. the window process starts; its trace says its stages up to `presented`, the first frame's Present;
3. this script watches, every half millisecond, for the window to be visible on screen (`IsWindowVisible` on a top-level
   window titled "Orbiters - N4N0" of a process that was not there before the run): `visible`;
4. after `--settle` seconds the app is told to quit (`--quit --sandbox <folder>`) and the run waits for it to be gone.

Warm runs use the same program file and the same sandbox (its settings and caches kept between runs, as on a computer
that used the app before). `--cold n` adds n runs that each start a fresh copy of the program files (a new path: Windows
reads and checks the program again, as after an update) in a copy of the warm sandbox (or of `--seed <folder>`); the
copy's
pages are dropped from Windows' file cache first (`drop_cache`), the rest of the system's are not (administrator rights). A sandbox's very first launch opens no window in
this harness, so the first warm launch is not counted and a first start ever is not measured.

Before each run the processor's load is read over half a second, and the graphics card's (nvidia-smi); a run that would
start above `--max-load` percent waits (a timing taken while other work ran is not a timing). `--against` names another
build to compare with on a computer that is never quiet: the two take turns, run by run, under the same load, and are
said apart (the other one as "against", in `<out>/against`). Writes `<out>/runs.tsv` (one row per run, every stage
in ms from the window process's birth, plus the launch's total from the service's birth; "own": without the sandbox's
private registry, which the person's own start does not load) and prints the median and the
worst run of each stage.
"""

import argparse
import ctypes
import errno
import hashlib
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

IS_WIN = sys.platform == "win32"
IS_MAC = sys.platform == "darwin"

if IS_WIN:
    import ctypes.wintypes as wt
    import psutil

    TITLE = "Orbiters - N4N0"
    user32 = ctypes.windll.user32
    EnumWindows = user32.EnumWindows
    EnumProc = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    POPEN_KW = {"creationflags": 0x08000000}
else:
    TITLE = "Orbiters - N4N0"
    POPEN_KW = {}

if IS_MAC:
    _cg = ctypes.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
    _cf = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
    _libc = ctypes.CDLL("/usr/lib/libSystem.B.dylib")

    _cg.CGWindowListCopyWindowInfo.restype = ctypes.c_void_p
    _cg.CGWindowListCopyWindowInfo.argtypes = [ctypes.c_uint32, ctypes.c_uint32]
    _cf.CFArrayGetCount.restype = ctypes.c_long
    _cf.CFArrayGetCount.argtypes = [ctypes.c_void_p]
    _cf.CFArrayGetValueAtIndex.restype = ctypes.c_void_p
    _cf.CFArrayGetValueAtIndex.argtypes = [ctypes.c_void_p, ctypes.c_long]
    _cf.CFDictionaryGetValue.restype = ctypes.c_void_p
    _cf.CFDictionaryGetValue.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
    _cf.CFNumberGetValue.restype = ctypes.c_bool
    _cf.CFNumberGetValue.argtypes = [ctypes.c_void_p, ctypes.c_long, ctypes.c_void_p]
    _cf.CFBooleanGetValue.restype = ctypes.c_bool
    _cf.CFBooleanGetValue.argtypes = [ctypes.c_void_p]
    _cf.CFStringGetCString.restype = ctypes.c_bool
    _cf.CFStringGetCString.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_long, ctypes.c_uint32]
    _cf.CFRelease.argtypes = [ctypes.c_void_p]

    _kCGWindowNumber = ctypes.c_void_p.in_dll(_cg, "kCGWindowNumber")
    _kCGWindowOwnerPID = ctypes.c_void_p.in_dll(_cg, "kCGWindowOwnerPID")
    _kCGWindowOwnerName = ctypes.c_void_p.in_dll(_cg, "kCGWindowOwnerName")
    _kCGWindowName = ctypes.c_void_p.in_dll(_cg, "kCGWindowName")
    _kCGWindowLayer = ctypes.c_void_p.in_dll(_cg, "kCGWindowLayer")
    _kCGWindowIsOnscreen = ctypes.c_void_p.in_dll(_cg, "kCGWindowIsOnscreen")

    _libc.mach_host_self.restype = ctypes.c_uint32
    _libc.host_statistics.restype = ctypes.c_int
    _libc.host_statistics.argtypes = [ctypes.c_uint32, ctypes.c_int, ctypes.c_void_p, ctypes.POINTER(ctypes.c_uint32)]


def _mac_cpu_ticks():
    counts = (ctypes.c_uint32 * 4)()
    cnt = ctypes.c_uint32(4)
    # HOST_CPU_LOAD_INFO = 3, layout: [user, system, idle, nice]
    if _libc.host_statistics(_libc.mach_host_self(), 3, counts, ctypes.byref(cnt)) != 0:
        return None
    return tuple(counts)


def cpu_percent(interval=0.5):
    if IS_WIN:
        return psutil.cpu_percent(interval=interval)
    if IS_MAC:
        a = _mac_cpu_ticks()
        time.sleep(interval)
        b = _mac_cpu_ticks()
        if not a or not b:
            return 0.0
        deltas = [(y - x) & 0xFFFFFFFF for x, y in zip(a, b)]
        total = sum(deltas)
        return 0.0 if total == 0 else 100.0 * (total - deltas[2]) / total
    return 0.0


def pid_exists(pid):
    if IS_WIN:
        return psutil.pid_exists(pid)
    try:
        os.kill(pid, 0)
        return True
    except OSError as e:
        return e.errno == errno.EPERM


def windows_of_title():
    if IS_WIN:
        found = []

        def each(hwnd, _):
            n = user32.GetWindowTextLengthW(hwnd)
            if n != len(TITLE):
                return True
            buf = ctypes.create_unicode_buffer(n + 1)
            user32.GetWindowTextW(hwnd, buf, n + 1)
            if buf.value == TITLE:
                pid = wt.DWORD()
                user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
                found.append((hwnd, pid.value, bool(user32.IsWindowVisible(hwnd))))
            return True

        EnumWindows(EnumProc(each), 0)
        return found

    if IS_MAC:
        found = []
        # kCGWindowListOptionOnScreenOnly (1) | kCGWindowListExcludeDesktopElements (16)
        arr = _cg.CGWindowListCopyWindowInfo(1 | 16, 0)
        if not arr:
            return found
        try:
            n = _cf.CFArrayGetCount(arr)
            buf = ctypes.create_string_buffer(256)
            for i in range(n):
                d = _cf.CFArrayGetValueAtIndex(arr, i)
                layer = ctypes.c_int64()
                lp = _cf.CFDictionaryGetValue(d, _kCGWindowLayer)
                if not lp or not _cf.CFNumberGetValue(lp, 4, ctypes.byref(layer)) or layer.value != 0:
                    continue
                on_p = _cf.CFDictionaryGetValue(d, _kCGWindowIsOnscreen)
                on = bool(_cf.CFBooleanGetValue(on_p)) if on_p else False
                if not on:
                    continue
                wname_p = _cf.CFDictionaryGetValue(d, _kCGWindowName)
                wname = buf.value.decode("utf-8", "replace") if wname_p and _cf.CFStringGetCString(wname_p, buf, 256, 0x08000100) else ""
                oname_p = _cf.CFDictionaryGetValue(d, _kCGWindowOwnerName)
                oname = buf.value.decode("utf-8", "replace") if oname_p and _cf.CFStringGetCString(oname_p, buf, 256, 0x08000100) else ""
                if wname == TITLE or (not wname and oname in (TITLE, "orbiters-desktop")):
                    wid = ctypes.c_int64()
                    pid = ctypes.c_int64()
                    wp = _cf.CFDictionaryGetValue(d, _kCGWindowNumber)
                    pp = _cf.CFDictionaryGetValue(d, _kCGWindowOwnerPID)
                    if wp and pp and _cf.CFNumberGetValue(wp, 4, ctypes.byref(wid)) and _cf.CFNumberGetValue(pp, 4, ctypes.byref(pid)):
                        found.append((wid.value, pid.value, True))
        finally:
            _cf.CFRelease(arr)
        return found

    return []


def busy_host():
    if IS_WIN:
        names = {p.info["name"].lower() for p in psutil.process_iter(["name"]) if p.info["name"]}
        return [n for n in ("vrchat.exe", "vrserver.exe") if n in names]
    try:
        out = subprocess.run(["ps", "-axo", "comm="], capture_output=True, text=True, timeout=5).stdout
        names = {os.path.basename(line.strip()).lower() for line in out.splitlines() if line.strip()}
        return [n for n in ("vrchat.exe", "vrchat", "vrserver", "obelisk-cli") if n in names]
    except Exception:
        return []


def graphics_card_load():
    """The graphics card's use in percent (NVIDIA's own tool), or None."""
    if not IS_WIN:
        return None
    try:
        out = subprocess.run(["nvidia-smi", "--query-gpu=utilization.gpu", "--format=csv,noheader,nounits"], capture_output=True,
                             text=True, timeout=10, **POPEN_KW).stdout
        return float(out.split()[0])
    except Exception:
        return None


def read_trace(path):
    rows = []
    if not os.path.exists(path):
        return rows
    with open(path, encoding="utf-8") as f:
        for line in f:
            parts = line.rstrip("\n").split("\t")
            if len(parts) != 4:
                continue
            role, pid, born_us, stages = parts
            st = {}
            for item in stages.split(", "):
                name, _, ms = item.rpartition(" ")
                if name and name not in st:
                    st[name] = float(ms)
            rows.append({"role": role, "pid": int(pid), "born_us": int(born_us), "stages": st})
    return rows


def program_of(exe):
    if not os.path.isdir(exe):
        return exe
    if IS_WIN:
        return os.path.join(exe, "orbiters-desktop.exe")
    bundle = os.path.join(exe, "Contents", "MacOS", "orbiters-desktop")
    if os.path.isfile(bundle):
        return bundle
    return os.path.join(exe, "orbiters-desktop")


def fresh_copy(exe, into):
    """The program and the libraries beside it, at a new path."""
    src = os.path.dirname(program_of(exe))
    os.makedirs(into, exist_ok=True)
    if IS_WIN:
        for name in os.listdir(src):
            if name.lower().endswith((".exe", ".dll")) and (name.lower().startswith("orbiters-desktop") or name.lower().endswith(".dll")):
                shutil.copy2(os.path.join(src, name), os.path.join(into, name))
        return os.path.join(into, "orbiters-desktop.exe")
    dst = os.path.join(into, os.path.basename(program_of(exe)))
    shutil.copy2(program_of(exe), dst)
    for name in os.listdir(src):
        if name.endswith(".dylib"):
            shutil.copy2(os.path.join(src, name), os.path.join(into, name))
    return dst


def drop_cache(folder):
    """Windows' cached pages of the files in `folder`, let go: a file opened without buffering, while nothing maps it, has its
    cached pages written and dropped (no administrator rights needed), so the next start reads the program from the disk and
    the antivirus looks at it again. A file it cannot open that way keeps its cache."""
    if not IS_WIN:
        return
    k = ctypes.WinDLL("kernel32", use_last_error=True)
    k.CreateFileW.restype = wt.HANDLE
    k.CreateFileW.argtypes = [wt.LPCWSTR, wt.DWORD, wt.DWORD, ctypes.c_void_p, wt.DWORD, wt.DWORD, wt.HANDLE]
    k.CloseHandle.argtypes = [wt.HANDLE]
    for name in os.listdir(folder):
        h = k.CreateFileW(os.path.join(folder, name), 0x80000000, 7, None, 3, 0x20000000, None)
        if h not in (None, wt.HANDLE(-1).value):
            k.CloseHandle(h)


def set_gpu(sandbox, gpu):
    """The window's GPU in the sandbox's settings (`window_gpu`), written before the service reads them."""
    if gpu is None:
        return
    import json
    f = os.path.join(sandbox, "config", "settings.json")
    s = {}
    if os.path.exists(f):
        with open(f, encoding="utf-8") as h:
            s = json.load(h)
    s["window_gpu"] = {"integrated": "integrated_gpu", "graphics-card": "graphics_card"}[gpu]
    os.makedirs(os.path.dirname(f), exist_ok=True)
    with open(f, "w", encoding="utf-8") as h:
        json.dump(s, h)


def one_run(exe, sandbox, trace, page, settle, timeout=20.0):
    before = {pid for _, pid, _ in windows_of_title()}
    env = dict(os.environ, ORBITERS_START_TRACE=trace)
    env.pop("ORBITERS_NO_NETWORK_LISTENING", None)
    t_launch = time.time()
    svc = subprocess.Popen([exe, "--page", page, "--sandbox", sandbox], env=env, stdin=subprocess.DEVNULL,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, **POPEN_KW)
    visible_at = None
    win_pid = None
    end = time.time() + timeout
    while time.time() < end:
        for hwnd, pid, vis in windows_of_title():
            if pid not in before and vis:
                visible_at = time.time()
                win_pid = pid
                break
        if visible_at:
            break
        time.sleep(0.0005 if IS_WIN else 0.002)
    # The window shows before its first frame (batch 1236): it is told to quit once that is there, or never came.
    while time.time() < end and visible_at and not any(
            r["role"] == "window" and r["pid"] == win_pid and r["born_us"] / 1e6 >= t_launch - 1.0 for r in read_trace(trace)):
        time.sleep(0.05)
    time.sleep(settle)
    subprocess.run([exe, "--quit", "--sandbox", sandbox], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                   stderr=subprocess.DEVNULL, timeout=60, **POPEN_KW)
    try:
        svc.wait(timeout=30)
    except subprocess.TimeoutExpired:
        svc.kill()
    # The window process too.
    for _ in range(100):
        if win_pid is None or not pid_exists(win_pid):
            break
        time.sleep(0.1)
    # Only this launch's lines: a process number comes back across runs, and the trace file keeps every run's lines.
    rows = [r for r in read_trace(trace) if r["born_us"] / 1e6 >= t_launch - 1.0]
    service = next((r for r in rows if r["role"] == "service" and r["pid"] == svc.pid), None)
    window = next((r for r in rows if r["role"] == "window" and (win_pid is None or r["pid"] == win_pid)), None)
    return t_launch, visible_at, service, window


def stats(values):
    v = sorted(values)
    if not v:
        return "-"
    p90 = v[min(len(v) - 1, int(round(0.9 * (len(v) - 1))))]
    return f"{statistics.median(v):.0f} / {p90:.0f} / {v[-1]:.0f}"


def mac_safe_sandbox(path):
    """On macOS, Unix socket sun_path is capped at 104 bytes; shorten long sandbox paths via /tmp."""
    if not IS_MAC or len(os.path.join(path, "local", "orbiters-single.sock").encode("utf-8")) < 98:
        return path
    h = hashlib.sha256(os.path.abspath(path).encode("utf-8")).hexdigest()[:12]
    return os.path.join(tempfile.gettempdir(), f"orb-sb-{h}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--runs", type=int, default=20)
    ap.add_argument("--cold", type=int, default=0)
    ap.add_argument("--gpu", choices=["integrated", "graphics-card"])
    ap.add_argument("--label", default="")
    ap.add_argument("--page", default="Home")
    ap.add_argument("--settle", type=float, default=2.5)
    ap.add_argument("--seed")
    ap.add_argument("--max-load", type=float, default=25.0)
    ap.add_argument("--against")
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    # Each build: its name, its program, its own folder (its sandboxes).
    builds = [(a.label or "this", program_of(os.path.abspath(a.exe)), a.out)]
    if a.against:
        builds.append(("against", program_of(os.path.abspath(a.against)), os.path.join(a.out, "against")))
        os.makedirs(builds[1][2], exist_ok=True)
    trace = os.path.join(a.out, "trace.tsv")
    plan = [("warm", i) for i in range(a.runs)] + [("cold", i) for i in range(a.cold)]
    # Warm runs: one sandbox, and one launch first that is not counted (it makes the sandbox's settings).
    for _, _, out in builds:
        warm_box = mac_safe_sandbox(os.path.join(out, "sandbox-warm"))
        if a.seed and not os.path.exists(warm_box):
            shutil.copytree(a.seed, warm_box)
    if a.runs:
        plan.insert(0, ("first", 0))
    results = []
    out_rows = open(os.path.join(a.out, "runs.tsv"), "a", encoding="utf-8")
    for (kind, i), (label, exe, out) in [(step, build) for step in plan for build in builds]:
        warm_box = mac_safe_sandbox(os.path.join(out, "sandbox-warm"))
        while True:
            busy = busy_host()
            if busy:
                print("waiting: running", busy, flush=True)
                time.sleep(30)
                continue
            load = cpu_percent(interval=0.5)
            if load > a.max_load:
                print(f"waiting: processor at {load:.0f} %", flush=True)
                time.sleep(5)
                continue
            gpu = graphics_card_load()
            if gpu is not None and gpu > a.max_load:
                print(f"waiting: graphics card at {gpu:.0f} %", flush=True)
                time.sleep(5)
                continue
            break
        if kind == "cold":
            box = mac_safe_sandbox(os.path.join(out, f"sandbox-cold-{i}"))
            if os.path.exists(box):
                shutil.rmtree(box)
            # A used computer's folders (the seed, else the warm runs' sandbox): a fresh sandbox's very first launch
            # opens no window in this harness.
            seed = a.seed or (warm_box if os.path.exists(warm_box) else None)
            if seed:
                shutil.copytree(seed, box, ignore=shutil.ignore_patterns("logs", "*.lock"))
            program = fresh_copy(exe, os.path.join(out, f"bin-cold-{i}-{int(time.time())}"))
            drop_cache(os.path.dirname(program))
        else:
            box, program = warm_box, exe
        if a.gpu:
            set_gpu(box, a.gpu)
        t_launch, visible_at, service, window = one_run(program, box, trace, a.page, a.settle)
        if kind == "cold":
            shutil.rmtree(os.path.dirname(program), ignore_errors=True)
            shutil.rmtree(box, ignore_errors=True)
        if kind == "first":
            print(f"{label} first launch (not counted): visible", None if not visible_at else f"{(visible_at - t_launch) * 1000:.0f} ms after launch", flush=True)
            continue
        if visible_at is None or (IS_WIN and not window):
            print(f"{label} {kind} {i}: no window trace or no visible window", flush=True)
            continue
        if window:
            born = window["born_us"] / 1e6
            st = dict(window["stages"])
            st["visible"] = (visible_at - born) * 1000
            launch_born = service["born_us"] / 1e6 if service else t_launch
            st["launch to visible"] = (visible_at - launch_born) * 1000
            st["launch to presented"] = (born + st.get("presented", 0) / 1000 - launch_born) * 1000
            if service:
                for k, v in service["stages"].items():
                    st["service " + k] = v
                st["window born after service"] = (born - launch_born) * 1000
                # A private registry is loaded for a sandbox only: the person's own start has none (seconds, on a busy disk).
                own = st.get("service sandbox registry", 0) - st.get("service sandbox folders", 0)
                st["launch to visible, own"] = st["launch to visible"] - own
                st["launch to presented, own"] = st["launch to presented"] - own
        else:
            st = {"launch to visible": (visible_at - t_launch) * 1000}
            st["visible"] = st["launch to visible"]
        st["load"] = load
        st["gpu load"] = gpu if gpu is not None else -1
        results.append(((label, kind), st))
        out_rows.write(f"{label}\t{kind}\t{i}\t" + "\t".join(f"{k}={v:.1f}" for k, v in st.items()) + "\n")
        out_rows.flush()
        print(f"{label} {kind} {i}: presented {st.get('presented', float('nan')):.0f} ms, visible {st['visible']:.0f} ms, "
              f"launch to visible {st['launch to visible']:.0f} ms (load {load:.0f} %)", flush=True)
    out_rows.close()
    for label, kind in [(label, kind) for kind in ("warm", "cold") for label, _, _ in builds]:
        rows = [st for k, st in results if k == (label, kind)]
        if not rows:
            continue
        print(f"\n{label} {kind}: {len(rows)} runs; median / p90 / worst, ms")
        keys = []
        for st in rows:
            for k in st:
                if k not in keys:
                    keys.append(k)
        for k in keys:
            print(f"  {k:32s} {stats([st[k] for st in rows if k in st])}")


if __name__ == "__main__":
    sys.exit(main())
