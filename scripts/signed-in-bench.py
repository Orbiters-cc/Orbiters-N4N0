"""The memory of the whole app signed in, left alone: the service and the window of a sandboxed app that is signed in to a made-up
Orbiters and a made-up VRChat (`signed-in-stand-in.py`), with 300 friends, 6 groups, years of history and 5,000 pictures.

    python scripts/signed-in-bench.py make <box> --filler <signed_in_box.exe> [--friends 300] [--rows 20000] [--pictures 5000]
    python scripts/signed-in-bench.py run <orbiters-desktop.exe> <box> --states seen,behind,minimised,closed [--bg default|<picture file>]
        [--settle 45] [--label x] [--out file.jsonl] [--shot file.png] [--walk]

`make` fills a sandbox's folders once (nothing of the person's is read). `run` starts the stand-in and the app with `--sandbox <box>`
and says, for each state, the private working set (Task Manager's "Memory") and the commit of every process of the app, as the
median of the last seconds. The states are taken in the order given, in one window. Nothing listens beyond this computer.
`visited` is the window back on Home after the pages of `--pages` were opened and scrolled, one after the other: what they left.
"""

import argparse
import ctypes
import hashlib
import importlib.util
import json
import os
import shutil
import statistics
import struct
import subprocess
import sys
import time
import zlib
from ctypes import wintypes as w

import psutil

ME = "usr_aaaaaaaa-0000-4000-8000-000000000000"
HERE = os.path.dirname(os.path.abspath(__file__))
QUIET = 0x08000000
u = ctypes.windll.user32
V = ctypes.c_void_p


def seal(data, entropy):
    """Windows' own protection for this user (DPAPI), as the app seals what it keeps. Only made-up values come here."""
    class Blob(ctypes.Structure):
        _fields_ = [("n", w.DWORD), ("p", ctypes.POINTER(ctypes.c_char))]
    of = lambda b: Blob(len(b), ctypes.cast(ctypes.create_string_buffer(b, len(b)), ctypes.POINTER(ctypes.c_char)))
    out = Blob()
    if not ctypes.windll.crypt32.CryptProtectData(ctypes.byref(of(data)), None, ctypes.byref(of(entropy)), None, None, 1, ctypes.byref(out)):
        raise ctypes.WinError()
    sealed = ctypes.string_at(out.p, out.n)
    ctypes.windll.kernel32.LocalFree(V(ctypes.addressof(out.p.contents)))
    return sealed


def stand_in_program():
    spec = importlib.util.spec_from_file_location("stand_in", os.path.join(HERE, "signed-in-stand-in.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def png_rows(width, height, rows):
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows, 1)) + chunk(b"IEND", b"")


def make(a):
    box = os.path.abspath(a.box)
    if os.path.exists(box):
        sys.exit(f"{box} is there already")
    os.makedirs(os.path.join(box, "local"))
    # VRChat's session of the made-up account, where the app keeps it.
    with open(os.path.join(box, "local", "vrchat-session.bin"), "wb") as f:
        f.write(seal(json.dumps({"auth": "authcookie_made-up", "two_factor_auth": "made-up"}).encode(), b"Orbiters.N4N0 VRChat session"))
    account = os.path.join(box, "config", "Unity", "Preferences", "MCB")
    os.makedirs(account)
    with open(os.path.join(account, "account_dev.dat"), "wb") as f:
        f.write(seal(json.dumps({"token": "orbit-made-up", "user": "9000001", "username": "Measured Member", "avatarUrl": None}).encode(), b"Orbiters.Toolkit account"))
    # A person's Windows folder has NVIDIA's shader cache. Without it their driver goes through the disk for a minute and more
    # before the first window of a new sandbox draws anything (2026-12-25).
    for d in ("local", "locallow"):
        os.makedirs(os.path.join(box, "account", "Home", "appdata", d, "NVIDIA", "DXCache"), exist_ok=True)
    print(subprocess.run([os.path.abspath(a.filler), box, ME, str(a.friends), str(a.rows)], check=True, capture_output=True, text=True).stdout.strip())
    # 5,000 pictures under VRChat's own names; 24 files on the disk, the others are links to them.
    root = os.path.join(box, "documents", "Pictures", "VRChat")
    kept, stand_in = [], stand_in_program()
    now = time.time()
    for n in range(a.pictures):
        t = time.localtime(now - n * 7000)
        folder = os.path.join(root, time.strftime("%Y-%m", t))
        os.makedirs(folder, exist_ok=True)
        name = os.path.join(folder, time.strftime("VRChat_%Y-%m-%d_%H-%M-%S.", t) + f"{n % 1000:03}_1920x1080.png")
        if n < 24:
            with open(name, "wb") as f:
                f.write(stand_in.png(1920, 1080, hashlib.sha256(name.encode()).digest()))
            kept.append(name)
        else:
            os.link(kept[n % 24], name)
        os.utime(name, (now - n * 7000,) * 2) if n < 24 else None
    print(f"{a.pictures} pictures, {sum(os.path.getsize(k) for k in kept) / 2**20:.0f} MB on the disk")


def settings(box, bg, mode):
    path = os.path.join(box, "config", "settings.json")
    s = json.load(open(path, encoding="utf8")) if os.path.exists(path) else {}
    s["development"] = True
    s.setdefault("orbit", {})["rendering"] = mode
    s.setdefault("usage", {}).update(enabled=False, told=True, told_perf=True, told_account=True)
    s["diagnostics"] = {"told": True, "enabled": False}
    look = s.setdefault("appearance", {})
    look["version"] = 2
    if os.path.isfile(bg):
        folder = os.path.join(box, "local", "Desktop", "Backgrounds")
        os.makedirs(folder, exist_ok=True)
        name = os.path.basename(bg)
        if not os.path.exists(os.path.join(folder, name)):
            shutil.copy(bg, folder)
        look.update(background="picture", picture=name)
    elif bg == "default":
        # What the app comes with.
        look.pop("background", None)
    else:
        look["background"] = bg
    with open(path, "w", encoding="utf8") as f:
        json.dump(s, f)


def processes(pid):
    out = []
    for p in [psutil.Process(pid)] + psutil.Process(pid).children(recursive=True):
        try:
            line = p.cmdline()
            role = "service" if p.pid == pid else line[1].strip("-") if len(line) > 1 else p.name()
            out.append((role, p))
        except psutil.Error:
            pass
    return out


def look(pid):
    out = {}
    for role, p in processes(pid):
        try:
            m = p.memory_full_info()
            out[role] = (m.uss / 2**20, m.private / 2**20, p.num_threads(), sum(p.cpu_times()[:2]))
        except psutil.Error:
            pass
    return out


def window_of(pid):
    ours = {p.pid for role, p in processes(pid) if role == "window"}
    found = []

    def each(h, _):
        owner, r = w.DWORD(), w.RECT()
        u.GetWindowThreadProcessId(V(h), ctypes.byref(owner))
        u.GetWindowRect(V(h), ctypes.byref(r))
        if owner.value in ours and u.IsWindowVisible(V(h)) and (r.right - r.left > 400 or u.IsIconic(V(h))):
            found.append(h)
        return True
    u.EnumWindows(ctypes.WINFUNCTYPE(ctypes.c_bool, V, V)(each), 0)
    return found[0] if found else None


def shot(hw, path):
    g = ctypes.windll.gdi32
    for f in (u.GetWindowDC, g.CreateCompatibleDC, g.CreateCompatibleBitmap):
        f.restype = V
    r = w.RECT()
    u.GetWindowRect(V(hw), ctypes.byref(r))
    W, H = r.right - r.left, r.bottom - r.top
    dc = u.GetWindowDC(V(hw))
    m = g.CreateCompatibleDC(V(dc))
    bm = g.CreateCompatibleBitmap(V(dc), W, H)
    g.SelectObject(V(m), V(bm))
    u.PrintWindow(V(hw), V(m), 2)
    px = ctypes.create_string_buffer(W * H * 4)
    g.GetDIBits(V(m), V(bm), 0, H, px, ctypes.create_string_buffer(struct.pack("<IiiHHIIiiII", 40, W, -H, 1, 32, 0, W * H * 4, 0, 0, 0, 0)), 0)
    g.DeleteObject(V(bm))
    g.DeleteDC(V(m))
    u.ReleaseDC(V(hw), V(dc))
    raw = px.raw
    rgb = bytearray(W * H * 3)
    rgb[0::3], rgb[1::3], rgb[2::3] = raw[2::4], raw[1::4], raw[0::4]
    with open(path, "wb") as f:
        f.write(png_rows(W, H, b"".join(b"\0" + rgb[y * W * 3:(y + 1) * W * 3] for y in range(H))))


# Where the sidebar's entries are, in a window of its first size (1280 x 820), top to bottom, Home last.
PAGES = [("Social", 179), ("Projects", 227), ("Photos", 275), ("History", 323), ("Events", 371), ("Settings", 762), ("Home", 131)]


def visit(hw, box, pages, out=None):
    """Every page opened by a press on its entry and scrolled, then Home, by the app's own made-up mouse (`dev_input.rs`)."""
    def do(line):
        with open(os.path.join(box, "input.txt"), "a", newline="\n") as f:
            f.write(line + "\n")
    for name, y in PAGES:
        if name not in pages and name != "Home":
            continue
        u.PostMessageW(V(hw), 0x86, 1, 0)
        u.PostMessageW(V(hw), 0x07, 0, 0)
        do(f"click 110 {y}")
        time.sleep(1.8)
        if out:
            shot(hw, f"{os.path.splitext(out)[0]}-{name}.png")
        for i in range(12):
            do(f"wheel {600 + i} 450 -360")
            time.sleep(0.12)
        time.sleep(1)
    do("gone")


def run(a):
    exe, box = os.path.abspath(a.exe), os.path.abspath(a.box)
    # A program from before the stand-in's switch would take the made-up session to VRChat itself.
    with open(exe, "rb") as f:
        if b"ORBITERS_SANDBOX_VRCHAT" not in f.read() and os.path.exists(os.path.join(box, "local", "vrchat-session.bin")):
            sys.exit("this program does not know the made-up VRChat: take local/vrchat-session.bin out of the box first")
    settings(box, a.bg, a.mode)
    stand_in = subprocess.Popen([sys.executable, os.path.join(HERE, "signed-in-stand-in.py"), "--log", os.path.join(box, "stand-in.log")], stdout=subprocess.PIPE, text=True, creationflags=QUIET)
    port = stand_in.stdout.readline().split()[1]
    env = dict(os.environ, ORBITERS_SANDBOX_API=f"http://127.0.0.1:{port}/", ORBITERS_SANDBOX_VRCHAT=f"http://127.0.0.1:{port}/", ORBITERS_NO_NETWORK_LISTENING="1")
    states = a.states.split(",")
    if "visited" in states:
        env["ORBITERS_DEV_INPUT"] = os.path.join(box, "input.txt")
        open(env["ORBITERS_DEV_INPUT"], "w").close()
    first = ["--hidden"] if states == ["closed"] else ["--page", "Home"]
    try:
        app = subprocess.Popen([exe, *first, "--sandbox", box], env=env, creationflags=QUIET, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    except OSError:
        stand_in.kill()
        raise
    cover = None
    try:
        hw = None
        if states != ["closed"]:
            until = time.time() + 30
            while hw is None and time.time() < until:
                time.sleep(0.5)
                hw = window_of(app.pid)
            if hw is None:
                sys.exit("no window")
            if a.at:
                # Runs beside each other: no window whole behind another.
                x, y = map(int, a.at.split(","))
                u.SetWindowPos(V(hw), None, x, y, 0, 0, 0x0001 | 0x0004 | 0x0010)
        for state in states:
            if state in ("used", "seen"):
                # Used for ten seconds (told it is active and that the mouse moves over it, by messages to this window alone:
                # nobody's focus, keyboard or mouse is taken), then left alone. "used" is measured while it goes on.
                for i in range(20):
                    u.PostMessageW(V(hw), 0x86, 1, 0)
                    u.PostMessageW(V(hw), 0x07, 0, 0)
                    u.PostMessageW(V(hw), 0x200, 0, (300 << 16) | (300 + i * 3))
                    time.sleep(0.5)
                if state == "used":
                    for i in range(8):
                        u.PostMessageW(V(hw), 0x200, 0, (300 << 16) | (300 + i * 3))
                        time.sleep(1)
            if state == "visited":
                visit(hw, box, a.pages.split(","), a.shot)
            if state == "behind":
                # An ordinary window over it: ours, without the focus.
                r = w.RECT()
                u.GetWindowRect(V(hw), ctypes.byref(r))
                cover = subprocess.Popen([sys.executable, "-c", f"import tkinter as t;r=t.Tk();r.overrideredirect(1);r.geometry('{r.right - r.left + 40}x{r.bottom - r.top + 40}+{r.left - 20}+{r.top - 20}');r.attributes('-topmost',1);r.mainloop()"], creationflags=QUIET)
            elif state == "minimised":
                u.ShowWindowAsync(V(hw), 7)
            elif state == "closed" and hw:
                u.PostMessageW(V(hw), 0x10, 0, 0)
            if state != "used":
                # Left alone, the window rests after 30 s and a video's decoder goes 5 s later: "seen" waits for both.
                time.sleep(a.settle if state in ("seen", "visited") or len(states) == 1 else a.settle * 0.45)
            seen = [look(app.pid) for _ in range(5) if not time.sleep(1)]
            roles = [r for r in seen[-1]]
            now = {r: [round(statistics.median(s[r][i] for s in seen if r in s), 1) for i in range(3)] for r in roles}
            cpu = {r: round((seen[-1][r][3] - seen[0][r][3]) / 4 * 100, 2) for r in roles if r in seen[0]}
            row = dict(label=a.label, bg=os.path.basename(a.bg), mode=a.mode, state=state, sum=round(sum(v[0] for v in now.values()), 1), private_ws_commit_threads=now, cpu_percent=cpu)
            print(json.dumps(row), flush=True)
            if a.out:
                with open(a.out, "a", encoding="utf8") as f:
                    f.write(json.dumps(row) + "\n")
            if a.shot and state == states[0]:
                shot(hw, a.shot)
            if a.walk:
                for role, p in processes(app.pid):
                    print(f"== {role}\n" + subprocess.run([sys.executable, a.walk, str(p.pid)], capture_output=True, text=True).stdout, flush=True)
            if cover and state == "behind":
                cover.kill()
                cover = None
    finally:
        if cover:
            cover.kill()
        try:
            subprocess.run([exe, "--quit", "--sandbox", box], env=env, timeout=20, creationflags=QUIET, stdout=subprocess.DEVNULL)
            app.wait(20)
        except subprocess.TimeoutExpired:
            print("the app did not quit: ended")
            for _, p in processes(app.pid):
                p.kill()
        stand_in.kill()


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="what", required=True)
    m = sub.add_parser("make")
    m.add_argument("box")
    m.add_argument("--filler", required=True)
    m.add_argument("--friends", type=int, default=300)
    m.add_argument("--rows", type=int, default=20000)
    m.add_argument("--pictures", type=int, default=5000)
    r = sub.add_parser("run")
    r.add_argument("exe")
    r.add_argument("box")
    r.add_argument("--states", default="seen")
    r.add_argument("--pages", default=",".join(n for n, _ in PAGES), help="what \"visited\" opens")
    r.add_argument("--bg", default="default")
    r.add_argument("--mode", default="normal")
    r.add_argument("--settle", type=float, default=48)
    r.add_argument("--label", default="")
    r.add_argument("--out")
    r.add_argument("--shot")
    r.add_argument("--walk")
    r.add_argument("--at", help="x,y: where on the screen the window goes")
    a = ap.parse_args()
    make(a) if a.what == "make" else run(a)


if __name__ == "__main__":
    main()
