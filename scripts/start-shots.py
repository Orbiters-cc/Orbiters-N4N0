"""The window's first frames, as seen from outside and (on a build that has them) from inside.

    python scripts/start-shots.py --exe <folder with orbiters-desktop.exe> --out <folder> --seed <used sandbox>
        [--page Home] [--lang en|fr] [--data yes|no] [--rendering normal|best_look|lite] [--label name]

A sandboxed service (`--sandbox`, never the installed app) over a copy of `--seed` (a sandbox a first launch has made:
a fresh one's very first launch opens no window in this harness). With `--data yes`, three small Unity projects are put
in the sandbox's Unity Hub list and a first launch on the Projects page lists them, so that the run captured has a
list from disk; with `--data no` the copy's data and caches are emptied first (what a first run has).

Two kinds of captures:
- from outside (every build): the window's own pixels (PrintWindow) the moment it is visible, 100 ms after, and settled
  (4 s), as `outside-<n>-<when>-<ms>ms.png`;
- from inside (builds with `start_shots`, batch 1230): `ORBITERS_START_SHOTS`, egui's own frames at the same moments.
"""
import argparse
import ctypes
import ctypes.wintypes as wt
import importlib.util
import json
import os
import shutil
import subprocess
import sys
import time

import struct
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("start_bench", os.path.join(HERE, "start-bench.py"))
bench = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bench)

user32 = ctypes.windll.user32
gdi32 = ctypes.windll.gdi32


def grab(hwnd):
    """The window's pixels, drawn by itself into a bitmap (works behind other windows; PW_RENDERFULLCONTENT)."""
    r = wt.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(r))
    w, h = r.right - r.left, r.bottom - r.top
    if w <= 0 or h <= 0:
        return None
    hdc = user32.GetWindowDC(hwnd)
    mem = gdi32.CreateCompatibleDC(hdc)
    bmp = gdi32.CreateCompatibleBitmap(hdc, w, h)
    gdi32.SelectObject(mem, bmp)
    user32.PrintWindow(hwnd, mem, 2)

    class BITMAPINFOHEADER(ctypes.Structure):
        _fields_ = [("biSize", wt.DWORD), ("biWidth", wt.LONG), ("biHeight", wt.LONG), ("biPlanes", wt.WORD),
                    ("biBitCount", wt.WORD), ("biCompression", wt.DWORD), ("biSizeImage", wt.DWORD),
                    ("biXPelsPerMeter", wt.LONG), ("biYPelsPerMeter", wt.LONG), ("biClrUsed", wt.DWORD),
                    ("biClrImportant", wt.DWORD)]

    bi = BITMAPINFOHEADER()
    bi.biSize = ctypes.sizeof(BITMAPINFOHEADER)
    bi.biWidth, bi.biHeight, bi.biPlanes, bi.biBitCount = w, -h, 1, 32
    buf = ctypes.create_string_buffer(w * h * 4)
    gdi32.GetDIBits(mem, bmp, 0, h, buf, ctypes.byref(bi), 0)
    gdi32.DeleteObject(bmp)
    gdi32.DeleteDC(mem)
    user32.ReleaseDC(hwnd, hdc)
    return Png(w, h, buf.raw)


class Png:
    """A window's BGRA pixels, written as an RGB PNG (no imaging library needed)."""

    def __init__(self, w, h, bgra):
        self.w, self.h, self.bgra = w, h, bgra

    def save(self, path):
        rows = []
        stride = self.w * 4
        for y in range(self.h):
            line = self.bgra[y * stride:(y + 1) * stride]
            rgb = bytearray(self.w * 3)
            rgb[0::3], rgb[1::3], rgb[2::3] = line[2::4], line[1::4], line[0::4]
            rows.append(b"\0" + bytes(rgb))

        def chunk(kind, data):
            return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

        with open(path, "wb") as f:
            f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", self.w, self.h, 8, 2, 0, 0, 0))
                    + chunk(b"IDAT", zlib.compress(b"".join(rows), 6)) + chunk(b"IEND", b""))


def add_projects(box):
    """Three small Unity projects in the sandbox's Unity Hub list (`hub_data_dir`: its local data's UnityHub)."""
    # Outside any dot-folder (the scan leaves projects inside one out, and this harness lives in one): the computer's temp.
    root = os.path.join(os.environ.get("TEMP", box), "orbiters-start-shots", "Unity")
    data = {}
    for name, sdk in (("Kitsune Avatar", "com.vrchat.avatars"), ("Night Market World", "com.vrchat.worlds"), ("Hoverboard Prop", "com.vrchat.avatars")):
        p = os.path.join(root, name)
        os.makedirs(os.path.join(p, "ProjectSettings"), exist_ok=True)
        os.makedirs(os.path.join(p, "Assets"), exist_ok=True)
        os.makedirs(os.path.join(p, "Packages"), exist_ok=True)
        with open(os.path.join(p, "ProjectSettings", "ProjectVersion.txt"), "w") as h:
            h.write("m_EditorVersion: 2022.3.22f1\n")
        with open(os.path.join(p, "Packages", "vpm-manifest.json"), "w") as h:
            json.dump({"dependencies": {sdk: {"version": "3.7.6"}}, "locked": {sdk: {"version": "3.7.6", "dependencies": {"com.vrchat.base": "3.7.6"}}, "com.vrchat.base": {"version": "3.7.6"}}}, h)
        data[p] = {"path": p, "title": name}
    hub = os.path.join(box, "local", "UnityHub")
    os.makedirs(hub, exist_ok=True)
    with open(os.path.join(hub, "projects-v1.json"), "w") as h:
        json.dump({"schema_version": "v1", "data": data}, h)


def empty_data(box):
    """What a first run has: no caches, no lists kept, nothing in the local data but the logs' folder."""
    for d in ("cache",):
        p = os.path.join(box, d)
        shutil.rmtree(p, ignore_errors=True)
        os.makedirs(p, exist_ok=True)
    local = os.path.join(box, "local")
    for name in os.listdir(local):
        if name != "logs":
            p = os.path.join(local, name)
            shutil.rmtree(p, ignore_errors=True) if os.path.isdir(p) else os.remove(p)


def settings(box, lang, rendering=None):
    f = os.path.join(box, "config", "settings.json")
    s = {}
    if os.path.exists(f):
        with open(f, encoding="utf-8") as h:
            s = json.load(h)
    s["language"] = lang
    s["window_gpu"] = "graphics_card"
    if rendering:
        s.setdefault("orbit", {})["rendering"] = rendering
    with open(f, "w", encoding="utf-8") as h:
        json.dump(s, h)


def launch(exe, box, page, env):
    return subprocess.Popen([exe, "--page", page, "--sandbox", box], env=env, stdin=subprocess.DEVNULL,
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, creationflags=0x08000000)


def quit_app(exe, box, env, svc):
    subprocess.run([exe, "--quit", "--sandbox", box], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                   stderr=subprocess.DEVNULL, timeout=60, creationflags=0x08000000)
    try:
        svc.wait(timeout=30)
    except subprocess.TimeoutExpired:
        svc.kill()
    time.sleep(1.0)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--seed", required=True)
    ap.add_argument("--page", default="Home")
    ap.add_argument("--lang", default="en")
    ap.add_argument("--data", default="yes")
    ap.add_argument("--rendering", choices=["lite", "normal", "best_look"], help="the window's look (settings orbit.rendering)")
    ap.add_argument("--label", default="")
    ap.add_argument("--keep", action="store_true", help="keep the sandbox (to look into)")
    a = ap.parse_args()
    exe = os.path.join(os.path.abspath(a.exe), "orbiters-desktop.exe")
    label = a.label or f"{a.page.lower()}-{a.lang}-{'data' if a.data == 'yes' else 'nodata'}"
    out = os.path.abspath(os.path.join(a.out, label))
    shutil.rmtree(out, ignore_errors=True)
    os.makedirs(out)
    box = os.path.join(out, "box")
    shutil.copytree(a.seed, box, ignore=shutil.ignore_patterns("logs", "*.lock"))
    settings(box, a.lang, a.rendering)
    env = dict(os.environ)
    env.pop("ORBITERS_START_SHOTS", None)
    while bench.busy_host():
        print("waiting: VRChat or SteamVR runs", flush=True)
        time.sleep(10)
    if a.data == "yes":
        add_projects(box)
        svc = launch(exe, box, "Projects", env)
        time.sleep(12)
        quit_app(exe, box, env, svc)
    else:
        empty_data(box)
    inside = os.path.join(out, "inside")
    os.makedirs(inside)
    env["ORBITERS_START_SHOTS"] = inside
    before = {pid for _, pid, _ in bench.windows_of_title()}
    t0 = time.time()
    svc = launch(exe, box, a.page, env)
    hwnd = None
    while time.time() < t0 + 20 and hwnd is None:
        for h, pid, vis in bench.windows_of_title():
            if pid not in before and vis:
                hwnd = h
                break
        else:
            time.sleep(0.0005)
    if hwnd is None:
        print("no window", flush=True)
        quit_app(exe, box, env, svc)
        return 1
    seen = time.time()
    n = 0
    grabbed = []
    for when, at in (("first", 0.0), ("after", 0.1), ("settled", 4.0)):
        wait = seen + at - time.time()
        if wait > 0:
            time.sleep(wait)
        img = grab(hwnd)
        ms = (time.time() - seen) * 1000
        if img:
            grabbed.append((os.path.join(out, f"outside-{n}-{when}-{ms:.0f}ms.png"), img))
        n += 1
    for path, img in grabbed:
        img.save(path)
    print(f"{label}: visible {(seen - t0) * 1000:.0f} ms after launch; captures in {out}", flush=True)
    quit_app(exe, box, env, svc)
    if not a.keep:
        shutil.rmtree(box, ignore_errors=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
