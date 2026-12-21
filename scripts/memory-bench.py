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
import io
import json
import os
import shutil
import statistics
import subprocess
import sys
import time

import psutil

NO_WINDOW = 0x08000000
DEAD_API = "http://127.0.0.1:9/"
GRAPHICS = {"d3d11.dll": "d3d11", "d3d12.dll": "d3d12", "d3d12core.dll": "d3d12", "vulkan-1.dll": "vulkan", "opengl32.dll": "opengl",
            "nvwgf2umx.dll": "nv-d3d", "nvoglv64.dll": "nv-gl", "nvldumdx.dll": "nv-loader", "igd10iumd64.dll": "intel-d3d11",
            "igd12umd64.dll": "intel-d3d12"}


def program_of(exe):
    return os.path.join(exe, "orbiters-desktop.exe") if os.path.isdir(exe) else exe


def busy_host():
    names = {(p.info["name"] or "").lower() for p in psutil.process_iter(["name"])}
    return [n for n in ("vrchat.exe", "vrserver.exe") if n in names]


def graphics_card_load():
    try:
        out = subprocess.run(["nvidia-smi", "--query-gpu=utilization.gpu", "--format=csv,noheader,nounits"], capture_output=True, text=True,
                             timeout=10, creationflags=NO_WINDOW).stdout
        return float(out.split()[0])
    except Exception:
        return None


def wait_quiet(max_load):
    while True:
        if os.path.exists(r"C:\Users\Enzo\.orbiters-build\STOP"):
            sys.exit("STOP raised")
        cpu = psutil.cpu_percent(interval=0.5)
        gpu = graphics_card_load() or 0
        if not busy_host() and cpu <= max_load and gpu <= max_load:
            return cpu, gpu
        time.sleep(2)


def role_of(p):
    try:
        cmd = p.cmdline()
    except psutil.Error:
        return "?"
    args = [a for a in cmd[1:]]
    first = args[0] if args else ""
    name = os.path.basename(cmd[0]).lower() if cmd else ""
    if not name.startswith("orbiters-desktop"):
        return name or "?"
    if first in ("", "--hidden", "--page", "--sandbox"):
        return "service"
    return first.lstrip("-")


def video_memory():
    """{pid: {luid: (dedicated, shared)}} in bytes, from one PDH sample."""
    out = subprocess.run(["typeperf", r"\GPU Process Memory(*)\Dedicated Usage", r"\GPU Process Memory(*)\Shared Usage", "-sc", "1"],
                         capture_output=True, text=True, timeout=30, creationflags=NO_WINDOW).stdout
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


def ours(exe_dir, roots):
    """The program's processes: every one whose program lies in `exe_dir`, and the children of those and of `roots`."""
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
    try:
        names = {os.path.basename(m.path).lower() for m in p.memory_maps(grouped=True)}
    except psutil.Error:
        return []
    return sorted({v for k, v in GRAPHICS.items() if k in names})


def sample(exe_dir, roots, skip=()):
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
        if not libs or len(samples) == 3:
            for pid, row in s.items():
                try:
                    libs[row["role"]] = sorted(set(libs.get(row["role"], [])) | set(libraries(psutil.Process(pid))))
                except psutil.Error:
                    pass
        time.sleep(max(0.0, 1.0 - (time.time() - t)))
    return samples, libs


def quit_app(exe, box):
    subprocess.run([exe, "--quit", "--sandbox", box], env=env(), stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                   timeout=60, creationflags=NO_WINDOW)


def desktop_state(exe, out, state, mode, settle, seconds):
    box = os.path.join(out, f"box-{mode}")
    first = not os.path.exists(box)
    settings_with(box, mode)
    if first:
        # A sandbox's first launch makes its folders and opens no window in a harness (start-bench.py): not counted.
        p = subprocess.Popen([exe, "--page", "Home", "--sandbox", box], env=env(), stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                             stderr=subprocess.DEVNULL, creationflags=NO_WINDOW)
        time.sleep(8)
        quit_app(exe, box)
        p.wait(timeout=60)
        settings_with(box, mode)
    args = ["--hidden"] if state == "tray" else ["--page", "Home"]
    svc = subprocess.Popen([exe, *args, "--sandbox", box], env=env(), stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                           creationflags=NO_WINDOW)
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
    vr_settle, vr_seconds = settle, seconds + 4
    bench = subprocess.Popen([exe, "--vr-idle-bench", "--modes", mode, "--states", state, "--settle", str(vr_settle), "--seconds", str(vr_seconds),
                              "--out", os.path.join(out, f"vr-{mode}-{state}.json")], env=env(), stdin=subprocess.DEVNULL,
                             stdout=open(os.path.join(out, f"vr-{mode}-{state}.txt"), "w"), stderr=subprocess.STDOUT, creationflags=NO_WINDOW)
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
    ap.add_argument("--states", default="tray,home,vr_idle,vr_quick_menu,vr_watch,vr_dashboard")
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
