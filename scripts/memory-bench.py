"""The memory bench (batch 1230, stream "memory"): what all of N4N0's processes together hold, per process, per state and mode.

    python scripts/memory-bench.py --exe <folder or orbiters-desktop.exe> --out <folder> [--label main]
        [--modes lite,normal,best_look] [--states tray,home,vr_idle,vr_quick_menu,vr_watch,vr_dashboard]
        [--seconds 20] [--settle 15] [--max-load 25]

For each state it starts the real program, never the installed app, and refuses while VRChat or SteamVR run:
- `tray`: a sandboxed service started hidden (`--hidden --sandbox <box>`), as at sign-in, no window;
- `home`: a sandboxed service started as a double-click does (`--page Home --sandbox <box>`), the window on Home;
- `vr_<state>`: `--vr-idle-bench --modes <mode> --states <state>` (the real overlay process against the stand-in of SteamVR,
  a private service in the bench's own process; see `vr_idle_bench.rs`), sampled while the bench measures.
The mode is written in the sandbox's settings (`orbit.rendering`) before the service reads them. A sandboxed run talks to a
dead loopback address in place of Orbiters' server (`ORBITERS_SANDBOX_API`), so nothing reaches production.

Each process of the program (and its children) is read once a second over `--seconds` after `--settle`: private bytes
(commit: Task Manager's "Commit size"), private working set ("Memory"), working set, dedicated and shared video memory
(`\\GPU Process Memory(*)`), threads, the graphics adapters it holds memory on, and the graphics libraries it loaded
(D3D11, D3D12, Vulkan, OpenGL: the backends). The median of the samples is the state's number, the largest its peak.
Writes `<out>/<label>.json` and prints a table: one row per state and mode, the sum over processes and each process.
"""

import argparse
import csv
import ctypes
import hashlib
import io
import json
import os
import shlex
import shutil
import statistics
import struct
import subprocess
import sys
import tempfile
import time

IS_WIN = sys.platform == "win32"
IS_MAC = sys.platform == "darwin"

if IS_WIN:
    import psutil
    NO_WINDOW = 0x08000000
    POPEN_KW = {"creationflags": NO_WINDOW}
else:
    POPEN_KW = {}

if IS_MAC:
    _libc = ctypes.CDLL("/usr/lib/libSystem.B.dylib")
    _libc.mach_host_self.restype = ctypes.c_uint32
    _libc.host_statistics.restype = ctypes.c_int
    _libc.host_statistics.argtypes = [ctypes.c_uint32, ctypes.c_int, ctypes.c_void_p, ctypes.POINTER(ctypes.c_uint32)]
    _libc.proc_pid_rusage.restype = ctypes.c_int
    _libc.proc_pid_rusage.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_void_p]
    _libc.proc_pidinfo.restype = ctypes.c_int
    _libc.proc_pidinfo.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_uint64, ctypes.c_void_p, ctypes.c_int]
    _libc.proc_pidpath.restype = ctypes.c_int
    _libc.proc_pidpath.argtypes = [ctypes.c_int, ctypes.c_void_p, ctypes.c_uint32]

DEAD_API = "http://127.0.0.1:9/"
GRAPHICS = {"d3d11.dll": "d3d11", "d3d12.dll": "d3d12", "d3d12core.dll": "d3d12", "vulkan-1.dll": "vulkan", "opengl32.dll": "opengl",
            "nvwgf2umx.dll": "nv-d3d", "nvoglv64.dll": "nv-gl", "nvldumdx.dll": "nv-loader", "igd10iumd64.dll": "intel-d3d11",
            "igd12umd64.dll": "intel-d3d12"}


def program_of(exe):
    if not os.path.isdir(exe):
        return exe
    if IS_WIN:
        return os.path.join(exe, "orbiters-desktop.exe")
    bundle = os.path.join(exe, "Contents", "MacOS", "orbiters-desktop")
    if os.path.isfile(bundle):
        return bundle
    return os.path.join(exe, "orbiters-desktop")


def _mac_cpu_ticks():
    counts = (ctypes.c_uint32 * 4)()
    cnt = ctypes.c_uint32(4)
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


def busy_host():
    if IS_WIN:
        names = {(p.info["name"] or "").lower() for p in psutil.process_iter(["name"])}
        return [n for n in ("vrchat.exe", "vrserver.exe") if n in names]
    try:
        out = subprocess.run(["ps", "-axo", "comm="], capture_output=True, text=True, timeout=5).stdout
        names = {os.path.basename(line.strip()).lower() for line in out.splitlines() if line.strip()}
        return [n for n in ("vrchat.exe", "vrchat", "vrserver", "obelisk-cli") if n in names]
    except Exception:
        return []


def graphics_card_load():
    if not IS_WIN:
        return None
    try:
        out = subprocess.run(["nvidia-smi", "--query-gpu=utilization.gpu", "--format=csv,noheader,nounits"], capture_output=True, text=True,
                             timeout=10, **POPEN_KW).stdout
        return float(out.split()[0])
    except Exception:
        return None


def wait_quiet(max_load):
    while True:
        if IS_WIN and os.path.exists(r"C:\Users\Enzo\.orbiters-build\STOP"):
            sys.exit("STOP raised")
        cpu = cpu_percent(interval=0.5)
        gpu = graphics_card_load() or 0
        if not busy_host() and cpu <= max_load and gpu <= max_load:
            return cpu, gpu
        time.sleep(2)


def role_of_cmd(cmd):
    args = [a for a in cmd[1:]]
    first = args[0] if args else ""
    name = os.path.basename(cmd[0]).lower() if cmd else ""
    if not name.startswith("orbiters-desktop"):
        return name or "?"
    if first in ("", "--hidden", "--page", "--sandbox"):
        return "service"
    return first.lstrip("-")


def role_of(p):
    if not IS_WIN:
        return role_of_cmd(p)
    try:
        cmd = p.cmdline()
    except psutil.Error:
        return "?"
    return role_of_cmd(cmd)


def video_memory():
    """{pid: {luid: (dedicated, shared)}} in bytes, from one PDH sample."""
    if not IS_WIN:
        return {}
    out = subprocess.run(["typeperf", r"\GPU Process Memory(*)\Dedicated Usage", r"\GPU Process Memory(*)\Shared Usage", "-sc", "1"],
                         capture_output=True, text=True, timeout=30, **POPEN_KW).stdout
    rows = [r for r in csv.reader(io.StringIO(out)) if r]
    if len(rows) < 2:
        return {}
    head, values = rows[0], rows[1]
    got = {}
    for name, value in zip(head[1:], values[1:]):
        try:
            inst = name.split("(", 1)[1].split(")", 1)[0]
            parts = inst.split("_")
            pid = int(parts[1])
            luid = parts[4][-5:]
            v = float(value)
        except (IndexError, ValueError):
            continue
        d = got.setdefault(pid, {}).setdefault(luid, [0.0, 0.0])
        d[0 if name.endswith("Dedicated Usage") else 1] += v
    return got


def _mac_pid_path(pid):
    buf = ctypes.create_string_buffer(4096)
    n = _libc.proc_pidpath(pid, buf, 4096)
    return buf.value.decode("utf-8", "replace") if n > 0 else ""


def _mac_ours(exe_dir, roots):
    """Returns {pid: cmd_list} for processes under `exe_dir` or descendants of `roots`."""
    out = subprocess.run(["ps", "-axo", "pid=,ppid=,command="], capture_output=True, text=True, timeout=10).stdout
    children = {}
    cmds = {}
    for line in out.splitlines():
        parts = line.strip().split(None, 2)
        if len(parts) < 3:
            continue
        try:
            pid, ppid = int(parts[0]), int(parts[1])
        except ValueError:
            continue
        children.setdefault(ppid, []).append(pid)
        cmds[pid] = parts[2]
    exe_dir_real = os.path.realpath(exe_dir)
    found = set()
    paths = {}
    for pid in roots:
        if pid in cmds:
            found.add(pid)
    for pid in cmds:
        path = _mac_pid_path(pid)
        if path:
            paths[pid] = path
            if os.path.realpath(os.path.dirname(path)) == exe_dir_real:
                found.add(pid)
    # Add recursive descendants of found roots
    stack = list(found)
    while stack:
        cur = stack.pop()
        for child in children.get(cur, ()):
            if child not in found:
                found.add(child)
                stack.append(child)
    result = {}
    for pid in found:
        if pid not in cmds:
            continue
        raw = cmds[pid]
        path = paths.get(pid) or _mac_pid_path(pid)
        if path and raw.startswith(path):
            tail = raw[len(path):]
            try:
                args = shlex.split(tail)
            except ValueError:
                args = tail.split()
            result[pid] = [path] + args
        else:
            try:
                result[pid] = shlex.split(raw)
            except ValueError:
                result[pid] = raw.split()
    return result


def ours(exe_dir, roots):
    """The program's processes: every one whose program lies in `exe_dir`, and the children of those and of `roots`."""
    if not IS_WIN:
        return _mac_ours(exe_dir, roots)
    found = {}
    for p in psutil.process_iter(["exe", "pid"]):
        e = (p.info["exe"] or "").lower()
        if e.startswith(exe_dir.lower()):
            found[p.pid] = p
    for r in list(found.values()) + [psutil.Process(x) for x in roots if psutil.pid_exists(x)]:
        try:
            for c in r.children(recursive=True):
                found[c.pid] = c
        except psutil.Error:
            pass
    return found


def libraries(p):
    if not IS_WIN:
        return []
    try:
        names = {os.path.basename(m.path).lower() for m in p.memory_maps(grouped=True)}
    except psutil.Error:
        return []
    return sorted({v for k, v in GRAPHICS.items() if k in names})


def sample(exe_dir, roots, skip=()):
    if IS_MAC:
        rows = {}
        rusage = (ctypes.c_uint8 * 296)()
        taskinfo = (ctypes.c_uint8 * 96)()
        for pid, cmd in _mac_ours(exe_dir, roots).items():
            if pid in skip:
                continue
            # RUSAGE_INFO_V4 = 4: ri_resident_size at +64, ri_phys_footprint at +72
            if _libc.proc_pid_rusage(pid, 4, rusage) != 0:
                continue
            rss, phys = struct.unpack_from("<QQ", bytes(rusage), 64)
            # PROC_PIDTASKINFO = 4: pti_threadnum (int32) at +84
            threads = 0
            if _libc.proc_pidinfo(pid, 4, 0, taskinfo, 96) >= 88:
                (threads,) = struct.unpack_from("<i", bytes(taskinfo), 84)
            # On macOS (Apple Silicon unified memory), ri_phys_footprint includes private dirty,
            # compressed pages, and Metal GPU allocations charged to the process (matches perf::own).
            rows[pid] = {
                "role": role_of_cmd(cmd),
                "commit": phys / 2**20,
                "private_ws": phys / 2**20,
                "ws": rss / 2**20,
                "dedicated": 0.0,
                "shared": 0.0,
                "adapters": [],
                "threads": threads,
            }
        return rows

    vm = video_memory()
    rows = {}
    for pid, p in ours(exe_dir, roots).items():
        if pid in skip:
            continue
        try:
            with p.oneshot():
                mi = p.memory_full_info()
                role = role_of(p)
                threads = p.num_threads()
        except psutil.Error:
            continue
        v = vm.get(pid, {})
        rows[pid] = {
            "role": role,
            "commit": mi.private / 2**20,
            "private_ws": mi.uss / 2**20,
            "ws": mi.rss / 2**20,
            "dedicated": sum(x[0] for x in v.values()) / 2**20,
            "shared": sum(x[1] for x in v.values()) / 2**20,
            "adapters": sorted(l for l, x in v.items() if x[0] + x[1] > 0),
            "threads": threads,
        }
    return rows


METRICS = ("commit", "private_ws", "ws", "dedicated", "shared", "threads")


def summarize(samples, libs):
    """Median and peak per role (a role's processes summed per sample) and of the total."""
    by_role = {}
    for s in samples:
        per = {}
        for row in s.values():
            r = per.setdefault(row["role"], {m: 0.0 for m in METRICS} | {"n": 0, "adapters": set()})
            for m in METRICS:
                r[m] += row[m]
            r["n"] += 1
            r["adapters"].update(row["adapters"])
        total = {m: sum(r[m] for r in per.values()) for m in METRICS}
        total["n"] = sum(r["n"] for r in per.values())
        total["adapters"] = set().union(*[r["adapters"] for r in per.values()]) if per else set()
        per["ALL"] = total
        for role, r in per.items():
            by_role.setdefault(role, []).append(r)
    out = {}
    for role, rs in by_role.items():
        o = {}
        for m in METRICS:
            vals = [r[m] for r in rs]
            # A role absent from a sample held nothing then: count it as zero for the median.
            vals += [0.0] * (len(samples) - len(vals))
            o[m] = round(statistics.median(vals), 1)
            o[m + "_peak"] = round(max(vals), 1)
        o["processes"] = max(r["n"] for r in rs)
        o["adapters"] = sorted(set().union(*[r["adapters"] for r in rs]))
        o["libraries"] = libs.get(role, [])
        out[role] = o
    return out


def settings_with(box, mode):
    f = os.path.join(box, "config", "settings.json")
    s = {}
    if os.path.exists(f):
        with open(f, encoding="utf-8") as h:
            s = json.load(h)
    s.setdefault("orbit", {})["rendering"] = mode
    s.setdefault("usage", {})["enabled"] = False
    os.makedirs(os.path.dirname(f), exist_ok=True)
    with open(f, "w", encoding="utf-8") as h:
        json.dump(s, h)


def env():
    e = dict(os.environ, ORBITERS_SANDBOX_API=DEAD_API, ORBITERS_NO_NETWORK_LISTENING="1")
    return e


def measure(exe, roots, settle, seconds, alive=lambda: True, skip=()):
    exe_dir = os.path.dirname(exe)
    time.sleep(settle)
    samples, libs = [], {}
    end = time.time() + seconds
    while time.time() < end and alive():
        t = time.time()
        s = sample(exe_dir, roots, skip)
        samples.append(s)
        if IS_WIN and (not libs or len(samples) == 3):
            for pid, row in s.items():
                try:
                    libs[row["role"]] = sorted(set(libs.get(row["role"], [])) | set(libraries(psutil.Process(pid))))
                except psutil.Error:
                    pass
        time.sleep(max(0.0, 1.0 - (time.time() - t)))
    return samples, libs


def quit_app(exe, box):
    subprocess.run([exe, "--quit", "--sandbox", box], env=env(), stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                   timeout=60, **POPEN_KW)


def mac_safe_sandbox(path):
    """On macOS, Unix socket sun_path is capped at 104 bytes; shorten long sandbox paths via /tmp."""
    if not IS_MAC or len(os.path.join(path, "local", "orbiters-single.sock").encode("utf-8")) < 98:
        return path
    h = hashlib.sha256(os.path.abspath(path).encode("utf-8")).hexdigest()[:12]
    return os.path.join(tempfile.gettempdir(), f"orb-mb-{h}")


def desktop_state(exe, out, state, mode, settle, seconds):
    box = mac_safe_sandbox(os.path.join(out, f"box-{mode}"))
    first = not os.path.exists(box)
    settings_with(box, mode)
    if first:
        # A sandbox's first launch makes its folders and opens no window in a harness (start-bench.py): not counted.
        p = subprocess.Popen([exe, "--page", "Home", "--sandbox", box], env=env(), stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                             stderr=subprocess.DEVNULL, **POPEN_KW)
        time.sleep(8)
        quit_app(exe, box)
        p.wait(timeout=60)
        settings_with(box, mode)
    args = ["--hidden"] if state == "tray" else ["--page", "Home"]
    svc = subprocess.Popen([exe, *args, "--sandbox", box], env=env(), stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                           **POPEN_KW)
    try:
        samples, libs = measure(exe, [svc.pid], settle, seconds, lambda: svc.poll() is None)
    finally:
        quit_app(exe, box)
        try:
            svc.wait(timeout=30)
        except subprocess.TimeoutExpired:
            svc.kill()
        time.sleep(2)
    return samples, libs


def vr_state(exe, out, state, mode, settle, seconds):
    if not IS_WIN:
        print(f"vr_{state}/{mode}: skipped (SteamVR --vr-idle-bench is Windows-only)", flush=True)
        return [], {}
    vr_settle, vr_seconds = settle, seconds + 4
    bench = subprocess.Popen([exe, "--vr-idle-bench", "--modes", mode, "--states", state, "--settle", str(vr_settle), "--seconds", str(vr_seconds),
                              "--out", os.path.join(out, f"vr-{mode}-{state}.json")], env=env(), stdin=subprocess.DEVNULL,
                             stdout=open(os.path.join(out, f"vr-{mode}-{state}.txt"), "w"), stderr=subprocess.STDOUT, **POPEN_KW)
    try:
        # The overlay starts, the stand-in waits 2 s then sets the state, then the bench's own settle.
        samples, libs = measure(exe, [bench.pid], 2 + vr_settle + 2, seconds, lambda: bench.poll() is None)
    finally:
        try:
            bench.wait(timeout=180)
        except subprocess.TimeoutExpired:
            bench.kill()
    # The bench process is the stand-in service plus the bench itself: named so.
    for s in samples:
        for row in s.values():
            if row["role"] == "vr-idle-bench":
                row["role"] = "service(bench)"
    libs = {("service(bench)" if k == "vr-idle-bench" else k): v for k, v in libs.items()}
    return samples, libs


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--label", default="run")
    ap.add_argument("--modes", default="lite,normal,best_look")
    default_states = "tray,home,vr_idle,vr_quick_menu,vr_watch,vr_dashboard" if IS_WIN else "tray,home"
    ap.add_argument("--states", default=default_states)
    ap.add_argument("--seconds", type=int, default=20)
    ap.add_argument("--settle", type=int, default=15)
    ap.add_argument("--max-load", type=float, default=25.0)
    a = ap.parse_args()
    exe = program_of(os.path.abspath(a.exe))
    out = os.path.abspath(a.out)
    os.makedirs(out, exist_ok=True)
    result_file = os.path.join(out, f"{a.label}.json")
    results = json.load(open(result_file)) if os.path.exists(result_file) else {}
    for state in a.states.split(","):
        for mode in a.modes.split(","):
            key = f"{state}/{mode}"
            load = wait_quiet(a.max_load)
            if state.startswith("vr_"):
                samples, libs = vr_state(exe, out, state[3:], mode, a.settle, a.seconds)
            else:
                samples, libs = desktop_state(exe, out, state, mode, a.settle, a.seconds)
            if not samples:
                print(f"{key}: no samples", flush=True)
                continue
            results[key] = {"load_before": load, "samples": len(samples), "roles": summarize(samples, libs)}
            json.dump(results, open(result_file, "w"), indent=1)
            r = results[key]["roles"]
            line = "  ".join(f"{role} {v['commit']:.0f}/{v['private_ws']:.0f}/{v['dedicated']:.0f}/{v['shared']:.0f}" for role, v in sorted(r.items()))
            print(f"{key:28} commit/privws/ded/shared MB: {line}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
