"""Shared preflight / postflight for VR sandbox turns (batch 1207). See README.md beside this file.

    python preflight.py pre  --owner <stream> --exe <orbiters-desktop.exe under vr-sandbox\\> [--camera] [--held left|right]
                             [--avatar "SDK: M3 edge marks"] [--logs <dir>] [--acquire] [--no-app] [--no-film]
    python preflight.py post --owner <stream> [--note "..."]
    python preflight.py facts [--owner <stream>]          read only: what the sandbox is now, no request that needs a turn

`pre` prints `READY` and the facts, or `NOT READY: <reason>` (exit 1) and, unless --keep-on-fail, releases the turn at once.
`post` releases the turn (the sandbox's own clean-up: app stopped, inputs released, start poses, VRChat camera off, menus
closed and checked), VRChat stays running, and writes one line to turns.log.
"""
import argparse
import glob
import json
import math
import os
import re
import socket
import struct
import subprocess
import sys
import time
import urllib.request
import uuid
import random
from pathlib import Path

SB = Path(__file__).resolve().parents[1]   # the controller of this same checkout (another one's until 2026-12-22)
sys.path.insert(0, str(SB))
import sandbox  # noqa: E402

sys.path.insert(0, str(Path(__file__).resolve().parent))
import wear  # noqa: E402

HERE = Path(__file__).resolve().parent
ROOT = Path(r"C:\Users\Enzo\.orbiters-build\vr-sandbox")
DATA = Path(os.environ.get("HARNESS_DATA") or HERE)   # what turns leave and read back (reference views, pictures, the log)
TURNS_LOG = DATA / "turns.log"
STATE = DATA / "state"
SHOTS = DATA / "shots"
FILM_PROBE = ROOT / "film-probe.exe"
import standin_paths  # noqa: E402  per-user paths only through it (12-07); VRChat's folder is shared, read only
VRCHAT_LOGS = standin_paths.vrchat_folder()

WORLD = "wrld_3206c49c-a07f-4851-a9e5-1ddb00ef4af1"   # After The Rain: every batch 1206/1207 tool uses it
USER = "usr_dfc96b2c-1aec-4775-9557-eef94a7f02c3"     # profile 1, the Orbiters test account (never the owner's)
PROFILE = 1
OSC_IN = 9000
DEFAULT_AVATAR = "SDK: M3 edge marks"
HEAD = [0.0, 1.65, 0.0]
LEFT = [-0.25, 1.2, -0.35]          # sandbox.py NEUTRAL_POSES
RIGHT = [0.25, 1.2, -0.35]
CAMERA_RIGHT = [0.22, 1.22, -0.36]  # camera-follow's clean_open
BUDGET_S = 180
LAUNCH_EXTRA_S = 240
WEAR_EXTRA_S = 420

T0 = time.monotonic()
DEADLINE = [T0 + BUDGET_S]
FACTS = {}
REAL = {}   # the owner's watched state when the test app started: {"since": epoch, "watch": sandbox.real_watch()}


class NotReady(Exception):
    pass


def say(*a):
    print(f"[{time.monotonic() - T0:5.0f}s] " + " ".join(str(x) for x in a), flush=True)


def fact(key, value):
    FACTS[key] = value
    say(f"{key}: {value}")


def left_s():
    return DEADLINE[0] - time.monotonic()


def need_time(step, seconds=5):
    if left_s() < seconds:
        raise NotReady(f"out of time before {step} ({BUDGET_S} s budget)")


def fix_path(p):
    """MSYS/Git Bash spellings: /c/Users/... and, under MSYS_NO_PATHCONV=1, C:\\c\\Users\\... both mean C:\\Users\\..."""
    if p is None:
        return None
    s = str(p)
    m = re.match(r"^/([a-zA-Z])/(.*)$", s)
    if m:
        s = f"{m.group(1).upper()}:/{m.group(2)}"
    m = re.match(r"^([a-zA-Z]):[\\/]+([a-zA-Z])[\\/]+(.*)$", s)
    if m and m.group(1).lower() == m.group(2).lower() and not Path(s).exists():
        s = f"{m.group(1).upper()}:\\{m.group(3)}"
    return Path(s).resolve()


def safe(owner):
    return re.sub(r"[^A-Za-z0-9._-]", "_", owner)


def utc(t=None):
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(t))


# ---- the sandbox ------------------------------------------------------------------------------------------------

def call(owner, args, timeout=None):
    return sandbox.remote(args, owner=owner, timeout=timeout)


def status():
    j = sandbox.controller_alive()
    if not j:
        return None
    return sandbox.remote({"action": "status"}, journal=j)


def pose(owner, device, p, q=(1, 0, 0, 0), s=0.0):
    return call(owner, {"action": "pose", "device": device, "position": list(p), "rotation": list(q), "duration_s": s})


def pitch_q(deg):
    h = math.radians(deg) / 2
    return [math.cos(h), math.sin(h), 0.0, 0.0]


def capture_small(owner, name):
    """A capture kept as a half-size left-eye JPEG (STANDARD "Evidence is small"); the raw PNGs go at once."""
    folder = SHOTS / safe(owner)
    folder.mkdir(parents=True, exist_ok=True)
    prefix = folder / name
    try:
        call(owner, {"action": "capture", "output_prefix": str(prefix)}, timeout=45)
    except Exception as error:
        say("capture failed:", str(error)[:160])
        return None
    out = None
    try:
        import cv2
        im = cv2.imread(f"{prefix}-left.png")
        if im is not None:
            out = folder / f"{name}.jpg"
            cv2.imwrite(str(out), cv2.resize(im, (im.shape[1] // 2, im.shape[0] // 2)), [cv2.IMWRITE_JPEG_QUALITY, 85])
    finally:
        for eye in ("left", "right"):
            Path(f"{prefix}-{eye}.png").unlink(missing_ok=True)
    return out


# ---- VRChat (read only) -----------------------------------------------------------------------------------------

def vrchat_listen_ports(pid):
    import psutil
    return sorted({c.laddr.port for c in psutil.net_connections("tcp") if c.pid == pid and c.status == psutil.CONN_LISTEN})


def oscquery(pid, path):
    for port in vrchat_listen_ports(pid):
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{port}{path}", timeout=2) as r:
                return json.loads(r.read().decode(errors="replace")), port
        except Exception:
            continue
    return None, None


def vrchat_log(create_time):
    """VRChat's own log of the session's VRChat: the newest output_log begun after it started (read only)."""
    paths = [p for p in glob.glob(str(VRCHAT_LOGS / "output_log_*.txt")) if os.path.getctime(p) >= create_time - 60]
    return max(paths, key=os.path.getctime) if paths else None


def world_of(path):
    joined = entered = None
    left_after = False
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            # VRChat writes "Entering Room" just before "Joining wrld_..." (same second): neither resets the other.
            if "[Behaviour] Joining wrld_" in line:
                joined = line.split("Joining ", 1)[1].strip()
            elif "[Behaviour] Entering Room:" in line:
                entered, left_after = line.split("Entering Room:", 1)[1].strip(), False
            elif "[Behaviour] OnLeftRoom" in line:
                left_after = True
    return joined, (None if left_after else entered), left_after


def vrchat_facts(st):
    """(facts, problem): the session's VRChat, its profile, OSC ports and world."""
    import psutil
    v = (st or {}).get("vrchat")
    if not v:
        return {"running": False}, "no VRChat in the session"
    pid = v["pid"]
    try:
        proc = psutil.Process(pid)
        cmd = " ".join(proc.cmdline())
        created = proc.create_time()
    except psutil.Error as error:
        return {"running": False}, f"VRChat {pid} gone ({error})"
    f = {"running": True, "pid": pid, "age_min": round(v["age_s"] / 60, 1)}
    m = re.search(r"--profile=(\d+)", cmd)
    f["profile"] = int(m.group(1)) if m else 0
    m = re.search(r"--osc=(\d+):", cmd)
    f["osc_launch"] = m.group(0) if m else "VRChat's own ports"
    info, port = oscquery(pid, "/?HOST_INFO")
    f["oscquery_port"] = port
    f["osc_in"] = (info or {}).get("OSC_PORT")
    log = vrchat_log(created)
    f["log"] = log and Path(log).name
    joined, entered, left = world_of(log) if log else (None, None, False)
    f["instance"] = joined
    f["room"] = entered
    if f["profile"] != PROFILE:
        return f, f"VRChat runs profile {f['profile']}, not {PROFILE} (the test account)"
    if m and not m.group(0).startswith(f"--osc={OSC_IN}:"):
        return f, f"VRChat runs on its own OSC ports ({m.group(0)}): the app follows no VRChat and shows no panel (osc_default missing)"
    if info is None:
        return f, "VRChat's OSCQuery does not answer (still starting?)"
    if f["osc_in"] != OSC_IN:
        return f, f"VRChat's OSCQuery says OSC input {f['osc_in']}, not {OSC_IN}"
    return f, None


def world_problem(f, world):
    if world == "any":
        return None
    inst = f.get("instance") or ""
    if not inst.startswith(world + ":"):
        return f"VRChat is not in the expected world ({inst[:60] or 'no Joining line'}; expected {world})"
    if f"~private({USER})" not in inst:
        return "VRChat's instance is not a private instance of the test account"
    if not f.get("room"):
        return "VRChat has joined but not entered the room yet"
    return None


def avatar_facts(pid):
    """VRChat's last avatar switch (its own log) and N4N0/Capture's live keys. OSCQuery's /avatar/change is NOT used: it echoes
    whatever was last sent to it."""
    import psutil
    try:
        s = wear.switches(psutil.Process(pid).create_time())
    except psutil.Error:
        s = []
    cap, _ = oscquery(pid, "/avatar/parameters/N4N0/Capture")
    keys = sorted(((cap or {}).get("CONTENTS") or {}).keys())
    return (s[-1][1] if s else "none since launch (the account's default)"), keys


def eac_stuck():
    """EAC's driver service marked for deletion: every launch fails 30005 until Windows restarts (memory eac-marked-for-deletion)."""
    r = subprocess.run(["reg", "query", r"HKLM\SYSTEM\CurrentControlSet\Services\EasyAntiCheat_EOSSys", "/v", "DeleteFlag"],
                       capture_output=True, text=True)
    return r.returncode == 0 and "0x1" in r.stdout


# ---- the app's vr-test.log --------------------------------------------------------------------------------------

class LogTail:
    """New text of <logs>/vr-test.log since construction, across one rotation (vr-test.old.log)."""

    def __init__(self, logs):
        self.cur = Path(logs) / "vr-test.log"
        self.old = Path(logs) / "vr-test.old.log"
        self.mark()

    def text(self):
        st = self.cur.stat() if self.cur.exists() else None
        if st and (self.ino is None or st.st_ino == self.ino):
            with open(self.cur, "rb") as f:
                f.seek(self.offset)
                return f.read().decode(errors="replace")
        # Rotated since the mark: the marked file is now vr-test.old.log (same file id), the current one is all new.
        rotated = b""
        if self.ino is not None and self.old.exists() and self.old.stat().st_ino == self.ino:
            with open(self.old, "rb") as f:
                f.seek(self.offset)
                rotated = f.read()
        return (rotated + (self.cur.read_bytes() if st else b"")).decode(errors="replace")

    def mark(self):
        st = self.cur.stat() if self.cur.exists() else None
        self.offset, self.ino = (st.st_size, st.st_ino) if st else (0, None)

    def lines(self, needle):
        return [line for line in self.text().splitlines() if needle in line]


def wait_for(tail, needle, seconds, bad=None):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        hits = tail.lines(needle)
        if hits:
            return hits[-1]
        if bad and tail.lines(bad) and time.monotonic() > end - 0.1:
            break
        time.sleep(0.5)
    return None


# ---- steps ------------------------------------------------------------------------------------------------------

def step_turn(a):
    st = status()
    h = ((st or {}).get("lease") or {}).get("holder")
    if h and h["owner"] == a.owner and sandbox.lease_args(a.owner)[1]:
        fact("turn", f"held by {a.owner} since {utc(h['since'])}")
        return st, False
    if not a.acquire:
        who = h["owner"] if h else "nobody"
        raise NotReady(f"you ({a.owner}) hold no sandbox turn ({who} holds it); take one first or pass --acquire")
    say("waiting for a turn ...")
    got = sandbox.acquire_turn(a.owner, wait_s=a.wait, say=lambda *x, **k: say(*x))
    T = time.monotonic()
    DEADLINE[0] = T + BUDGET_S
    fact("turn", f"granted to {a.owner} at {utc()} (vrchat {got.get('vrchat')}, moved since launch {got.get('avatar_moved_since_launch')})")
    return status(), True


def launch_vrchat(a):
    if eac_stuck():
        raise NotReady("EAC's driver service is marked for deletion (DeleteFlag 1): every VRChat launch fails 30005 until Windows restarts; tell the owner")
    DEADLINE[0] += LAUNCH_EXTRA_S
    inst = f"{random.randint(10000, 99999)}~private({USER})~region(eu)~nonce({uuid.uuid4()})"
    say(f"launching VRChat (profile {PROFILE}, VRChat's own OSC ports, {a.world}) - one EAC launch")
    r = call(a.owner, {"action": "vrchat", "world_id": a.world if a.world != "any" else WORLD, "instance": inst, "user_id": USER,
                       "profile": PROFILE, "osc_default": True}, timeout=480)
    fact("vrchat_launch", r)
    FACTS["launched"] = True
    # Into the room and OSCQuery up.
    while left_s() > 0:
        st = status()
        f, problem = vrchat_facts(st)
        if not problem and not world_problem(f, a.world):
            return st
        time.sleep(3)
    raise NotReady(f"VRChat launched but not ready in time: {problem or world_problem(f, a.world)}")


def step_vrchat(a, st):
    f, problem = vrchat_facts(st)
    if not problem:
        problem = world_problem(f, a.world)
        if problem and "not entered the room yet" in problem:
            for _ in range(20):
                time.sleep(3)
                f, _p = vrchat_facts(status())
                problem = world_problem(f, a.world)
                if not problem:
                    break
    if not problem:
        fact("vrchat", f)
        return st
    say("VRChat:", problem)
    if not f.get("running"):
        if a.no_launch:
            raise NotReady(problem + " (--no-launch)")
        return launch_vrchat(a)
    # A VRChat of the wrong profile/ports/world: only a cold restart fixes it (one launch).
    if a.no_launch:
        raise NotReady(problem + " (--no-launch: a cold restart would fix it)")
    if eac_stuck():
        raise NotReady(problem + "; and EAC is marked for deletion, so no relaunch is possible until Windows restarts")
    if not a.cold_approved:   # it closes VRChat and costs an EAC launch: the orchestrator decides (2026-12-06)
        raise NotReady(problem + '; a cold restart would fix it, and needs --cold-approved "<who told you, why>"')
    say("cold restart of the session for a clean VRChat (acquire --cold, approved: " + a.cold_approved + ") ...")
    try:
        sandbox.acquire_turn(a.owner, wait_s=300, cold=True, say=lambda *x, **k: say(*x), cold_approved=a.cold_approved)
    except sandbox.EacBlocked as error:
        raise NotReady(f"{problem}; cold restart refused: {error}")
    return launch_vrchat(a)


def step_neutral(a, st):
    h = ((st or {}).get("lease") or {}).get("holder") or {}
    if h.get("app"):
        say("your turn still runs an app: app_stop")
        call(a.owner, {"action": "app_stop"})
    for attempt in (1, 2):
        need_time("neutral", 20)
        r = call(a.owner, {"action": "neutral"}, timeout=90)
        menus = r.get("menus") or {}
        main, quick = str(menus.get("main_menu", "?")), str(menus.get("quick_menu", "?"))
        say(f"neutral #{attempt}: main menu: {main}; quick menu: {quick}")
        if "STILL OPEN" in main or "STILL OPEN" in quick:
            continue
        seen = menus_by_picture(a)
        fact("menus", f"main menu {main}; quick menu {quick}; by picture: {seen}")
        fact("poses", "inputs released, head and hands at the start poses, VRChat camera off (OSC Mode 0)")
        return
    raise NotReady(f"a VRChat menu stays open after two neutral passes (main: {main}; quick: {quick})")


def menus_by_picture(a):
    """The sandbox's own Quick Menu check measures navy pixels low in the view; on the navy floor where the avatar stood on
    12-06 15:00 it reads 1.00 with NO menu and 0.49 with the Quick Menu, so its 'closed' left the Quick Menu open. The
    preflight looks itself (wear.menu_seen, regression set regress/): a menu seen gets one press and another look."""
    # The look of the regression set: head yaw 10 pitch -35 (the Quick Menu sits low, by the left hand); level again after.
    hq = qmul([1.0, 0.0, 0.0, 0.0], pitch_q(-35))
    eye = wear.Eye(call, a.owner, SHOTS / safe(a.owner), say, HEAD, hq)
    try:
        eye.head_at(0.0)
        return look_and_close(a, eye)
    finally:
        pose(a.owner, "head", HEAD)


def look_and_close(a, eye):
    seen = []
    for attempt in range(3):
        small, _ = eye.capture(f"menus-{attempt}")
        s = wear.menu_seen(small)
        seen.append(s)
        if s == "nothing":
            return " -> ".join(seen) if len(seen) > 1 else "nothing open"
        if attempt == 2:
            break
        say(f"menus: the picture shows the {s} open after the sandbox's neutral: one press")
        call(a.owner, {"action": "menu", "device": "left", "menu": "quick"})
        time.sleep(1.8)
    raise NotReady(f"a VRChat menu stays open by picture ({' -> '.join(seen)}); pictures {SHOTS / safe(a.owner)}\\menus-*.jpg")


def qmul(a, b):
    w1, x1, y1, z1 = a
    w2, x2, y2, z2 = b
    return [w1 * w2 - x1 * x2 - y1 * y2 - z1 * z2, w1 * x2 + x1 * w2 + y1 * z2 - z1 * y2, w1 * y2 - x1 * z2 + y1 * w2 + z1 * x2, w1 * z2 + x1 * y2 - y1 * x2 + z1 * w2]


def step_avatar(a, st):
    """Worn = VRChat's own log says it switched to the avatar AND its unique parameter is live in OSCQuery (wear.worn). OSC
    /avatar/change cannot wear a Build & Test avatar (OSCQuery only echoes it), so it is never sent. Else the menu path, one retry."""
    import psutil
    pid = st["vrchat"]["pid"]
    created = psutil.Process(pid).create_time()
    ok, detail = wear.worn(oscquery, pid, created, a.avatar)
    if ok:
        fact("avatar", f"{a.avatar}: {detail}")
        return
    if a.no_laser or not a.avatar.startswith("SDK: "):
        raise NotReady(f"avatar {a.avatar} not worn ({detail})")
    say(f"avatar: {a.avatar} not worn ({detail}): the menu path")
    DEADLINE[0] += WEAR_EXTRA_S
    folder = SHOTS / safe(a.owner)
    hq = qmul([1.0, 0.0, 0.0, 0.0], pitch_q(-35))
    errors = []
    for attempt in (1, 2):
        need_time("the menu wear", 60)
        try:
            wear.wear(call, a.owner, folder, a.avatar, say, hq, LEFT, RIGHT, HEAD, until=DEADLINE[0] - 20, create_time=created)
        except wear.MenuNotOpen as error:   # fail fast: no second try when no menu is seen open
            call(a.owner, {"action": "neutral"}, timeout=90)
            raise NotReady(f"avatar {a.avatar} not worn: {error}")
        except Exception as error:   # WearError, or a capture that timed out
            errors.append(str(error)[:200])
            say(f"  wear try {attempt}: {errors[-1]}")
            if "timed out" in errors[-1]:   # the sandbox itself stopped answering (16:22Z: SteamVR's compositor hung): no second try
                raise NotReady(f"avatar {a.avatar} not worn: the sandbox stopped answering during the wear ({errors[-1]}); "
                               "see SteamVR's vrcompositor.txt for a watchdog abort")
        for _ in range(6):   # the switch line comes a moment after Apply; worn() waits for the parameter itself
            ok, detail = wear.worn(oscquery, pid, created, a.avatar)
            if ok or "last switch" not in detail:
                break
            time.sleep(1.5)
        if ok:
            break
        say(f"  wear try {attempt}: not worn ({detail})")
        call(a.owner, {"action": "neutral"}, timeout=90)
    if not ok:
        call(a.owner, {"action": "neutral"}, timeout=90)
        raise NotReady(f"avatar {a.avatar} not worn after two menu tries ({detail}; {' / '.join(errors) or 'no error'}); pictures {folder}\wear-*.jpg")
    fact("avatar", f"{a.avatar}, worn by the menu path: {detail}")
    # The path's last press closed the Quick Menu; a neutral pass checks it and puts head and hands back.
    step_neutral(a, status())


def step_respawn(a):
    """The avatar back at the world's spawn by VRChat's Quick Menu (respawn.py), proven by the view; M3 stays worn."""
    import respawn
    need_time("the respawn", 45)
    hq = qmul([1.0, 0.0, 0.0, 0.0], pitch_q(-35))
    try:
        proof = respawn.respawn(call, a.owner, SHOTS / safe(a.owner), say, hq, LEFT, RIGHT, HEAD, until=DEADLINE[0] - 5)
    except (respawn.RespawnError, wear.WearError) as error:
        call(a.owner, {"action": "neutral"}, timeout=90)
        raise NotReady(f"respawn: {error}")
    fact("respawn", proof)
    step_neutral(a, status())


def step_app(a):
    exe = fix_path(a.exe)
    if not exe.is_file():
        raise NotReady(f"no app at {exe}")
    if not exe.is_relative_to(ROOT):
        raise NotReady(f"the app must be copied under {ROOT} (the sandbox refuses others): {exe}")
    logs = fix_path(a.logs) if a.logs else exe.parent / "logs"
    logs.mkdir(parents=True, exist_ok=True)
    fact("app_exe", f"{exe} ({exe.stat().st_size // 1048576} MB, built {time.strftime('%H:%M', time.localtime(exe.stat().st_mtime))})")
    for attempt in (1, 2):
        need_time("the app start", 30)
        tail = LogTail(logs)
        # The stand-in account is prepared here too, with this sandbox.py: a controller started before a fix to its links
        # (it cannot restart while VRChat must stay) then finds them in place.
        _, additions = sandbox.app_account(a.owner)
        # What the sandbox hands the app (its environment plus these): refused while it still points at the real home.
        problems = standin_paths.environment_problems({**os.environ, **additions}, a.owner)
        if problems:
            raise NotReady("the app would get the owner's real home: " + "; ".join(problems))
        r = call(a.owner, {"action": "app", "app_exe": str(exe), "logs": str(logs)})
        app_up = time.monotonic()
        # The owner's state the test app must leave alone (REAL-FOLDER-AUDIT.md: registry, SteamVR, his history files),
        # checked again before READY and at post.
        REAL["since"] = time.time() - 2
        REAL["watch"] = sandbox.real_watch()
        # The app must run on its stand-in account, never the owner's own folders (2026-12-06: a sandbox camera measure
        # became the value his app used). An old controller gives no account: refused too.
        account = r.get("account")
        problem = (sandbox.app_account_problem(r["app_pid"], account) if account else
                   "the sandbox started the app on the owner's own account folders (a controller older than the stand-in account)")
        if problem:
            call(a.owner, {"action": "app_stop"})
            raise NotReady(f"the app is not isolated from the owner's folders: {problem}")
        fact("app_account", f"stand-in {account} (environment checked, no file of the owner's Orbiters folders open)")
        say(f"app started (pid {r.get('app_pid')}), waiting for 'panels: may show' ...")
        line = None
        end = time.monotonic() + min(75, left_s() - 5)
        while time.monotonic() < end:
            hits = tail.lines("panels: may show")
            if hits:
                line = hits[-1][21:].strip()[:200]
                break
            # Builds before 9be93ce4 (nightly.10 and older) log no "panels:" line: their "buttons:" line means the panels
            # run round VRChat's menus (camera-follow's proof.py criterion).
            if not tail.lines("panels:") and tail.lines("buttons:"):
                time.sleep(3)
                if not tail.lines("panels: all off"):
                    line = "no 'panels:' line in this build (before 9be93ce4); its 'buttons:' line says the panels run"
                    break
            time.sleep(1)
        if line:
            fact("app", f"pid {r.get('app_pid')}, logs {logs}")
            fact("panels", line)
            buttons = tail.lines("buttons:")
            if buttons:
                fact("buttons", buttons[-1][21:].strip()[:160])
            return logs, app_up
        offs = tail.lines("panels: all off")
        last = offs[-1][21:].strip()[:220] if offs else None
        say(f"no 'panels: may show' (last: {last or 'no panels: line at all'}); app_stop")
        call(a.owner, {"action": "app_stop"})
        time.sleep(2)
    if last:
        raise NotReady(f"the app never says 'panels: may show'; last: {last}")
    raise NotReady("the app logs no 'panels:' line (a release build needs sandbox_test_app to see the sandbox's SteamVR; or it did not start: see vr-sandbox\\app-err.log)")


def panel_in_view(line):
    m = re.search(r"panel Matrix34 \{ m: \[\[([^\]]+)\], \[([^\]]+)\], \[([^\]]+)\]\]", line)
    if not m:
        return None, "no panel matrix in the line"
    rows = [[float(x) for x in g.split(",")] for g in m.groups()]
    p = [rows[0][3], rows[1][3], rows[2][3]]
    d = [p[0] - HEAD[0], p[1] - HEAD[1], p[2] - HEAD[2]]
    dist = math.sqrt(sum(x * x for x in d)) or 1e-9
    fwd = [0.0, -math.sin(math.radians(35)), -math.cos(math.radians(35))]   # the head 35 deg down, looking along -Z
    ang = math.degrees(math.acos(max(-1, min(1, sum(x * y for x, y in zip(d, fwd)) / dist))))
    return (p, dist, ang), None


def open_camera(a, tail, first):
    o = a.owner
    if first:
        call(o, {"action": "camera_mode", "mode": 0})
        time.sleep(1.2)
    pose(o, "head", HEAD, pitch_q(-35), 0.3)
    pose(o, "left", LEFT, (1, 0, 0, 0), 0.3)
    pose(o, "right", CAMERA_RIGHT, (1, 0, 0, 0), 0.3)
    time.sleep(0.5)
    tail.mark()
    call(o, {"action": "camera", "device": "right"})
    return wait_for(tail, "camera reckon: opened", 6)


def step_camera(a, logs, app_up):
    # The app's first seconds: other turns opened the camera 30-45 s after the app's start.
    settle = app_up + a.camera_settle - time.monotonic()
    if settle > 0:
        say(f"camera: {settle:.0f} s more for the app to settle")
        time.sleep(settle)
    tail = LogTail(logs)
    line = None
    for attempt in (1, 2, 3):
        need_time("the camera", 15)
        line = open_camera(a, tail, attempt == 1)
        if line:
            FACTS["camera_tries"] = attempt
            break
        # 2026-12-06: the gesture sometimes leaves VRChat's Quick Menu open instead of the camera (camera-patterns-2's first try,
        # both of this script's first tries); one short left menu press closes it and the next gesture opens the camera.
        # Toggling blindly also covers a press that opened one: three tries see a closed menu at least once.
        say(f"camera try {attempt}: no 'camera reckon: opened'; picture, one Quick Menu toggle, again")
        capture_small(a.owner, f"camera-fail-{attempt}")
        call(a.owner, {"action": "menu", "device": "left", "menu": "quick"})
        time.sleep(2.0)
    if not line:
        call(a.owner, {"action": "neutral"}, timeout=90)
        raise NotReady(f"VRChat's camera did not open (no 'camera reckon: opened' after three tries); pictures {SHOTS / safe(a.owner)}\\camera-fail-*.jpg")
    view, why = panel_in_view(line)
    if view is None:
        raise NotReady("camera opened but its pose is unreadable: " + why)
    p, dist, ang = view
    shot = capture_small(a.owner, "camera-open")
    fact("camera", f"opened ({line[21:80].strip()}...), panel at [{p[0]:.2f}, {p[1]:.2f}, {p[2]:.2f}] m, {dist:.2f} m from the head, "
                   f"{ang:.0f} deg off the view (head 35 deg down); picture {shot}")
    if ang > a.view_deg or not 0.1 < dist < 1.2:
        raise NotReady(f"VRChat's camera opened out of view: {ang:.0f} deg off the head's view, {dist:.2f} m away (a lowered hand?)")
    if a.held:
        i = 0 if a.held == "left" else 1
        tail.mark()
        call(a.owner, {"action": "input", "device": a.held, "input": "grip", "value": 1.0})
        hit = None
        end = time.monotonic() + 5
        while time.monotonic() < end and not hit:
            for l in tail.lines("camera reckon: Happened"):
                if f"taken: Some({i})" in l:
                    hit = l
            time.sleep(0.4)
        if not hit:
            seen = tail.lines("camera reckon: Happened")
            raise NotReady(f"the {a.held} grip did not take the camera (no 'taken: Some({i})'; last: {(seen[-1][21:160] if seen else 'nothing')})")
        fact("held", f"{a.held} hand holds VRChat's camera ({hit[21:140].strip()})")


def film_budget(render):
    w, h = render
    native = (2 * 1024 ** 3) // (w * h * 4 * 2)
    return native


PROBE_EXIT_S = 5.0


class ProbeRun:
    def __init__(self, returncode, stdout, stderr, hung_at_exit):
        self.returncode, self.stdout, self.stderr, self.hung_at_exit = returncode, stdout, stderr, hung_at_exit


def run_probe(args, env, folder, timeout_s, ready=None):
    """A probe (film-probe / motion-probe) run with its output in files, never pipes: round 8 (2026-12-20) lost a turn when
    film-probe printed its summary, then hung in VR_Shutdown, and subprocess.run blocked on its pipes past its own timeout.
    Once the summary line is written the probe gets PROBE_EXIT_S to exit, then it is ended (its frames are already on disk).
    `ready`: called with the Popen once the probe prints `ready` (the caller then plays its motion), returns its result."""
    folder = Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    out_p, err_p = folder / "probe-out.txt", folder / "probe-err.txt"
    with open(out_p, "w", encoding="utf-8") as out_f, open(err_p, "w", encoding="utf-8") as err_f:
        pr = subprocess.Popen(args, stdout=out_f, stderr=err_f, stdin=subprocess.DEVNULL, close_fds=True,
                              creationflags=subprocess.CREATE_NO_WINDOW, env=env)
    text = lambda p: p.read_text(encoding="utf-8", errors="replace") if p.exists() else ""
    end = time.monotonic() + timeout_s
    played = None
    if ready is not None:
        while time.monotonic() < end and "ready" not in text(out_p) and pr.poll() is None:
            time.sleep(0.01)
        if "ready" not in text(out_p):
            _end_probe(pr)
            raise RuntimeError(f"probe not ready: {text(out_p)[:200]!r} {text(err_p)[:200]!r}")
        played = ready(pr)
        end = time.monotonic() + timeout_s
    summary_at = None
    hung = False
    while pr.poll() is None:
        now = time.monotonic()
        if summary_at is None and '{"frames"' in text(out_p):
            summary_at = now
        if (summary_at is not None and now - summary_at > PROBE_EXIT_S) or now > end:
            hung = summary_at is not None
            _end_probe(pr)
            break
        time.sleep(0.05)
    code = pr.returncode if not hung else 0
    r = ProbeRun(code, text(out_p), text(err_p), hung)
    r.played = played
    return r


def _end_probe(pr):
    """Our own probe only (its pid), the whole tree: never VRChat, SteamVR or the app."""
    subprocess.run(["taskkill", "/PID", str(pr.pid), "/T", "/F"], capture_output=True, timeout=20, creationflags=subprocess.CREATE_NO_WINDOW)
    try:
        pr.wait(timeout=10)
    except subprocess.TimeoutExpired:
        pass


def step_film(a, st):
    render = (st or {}).get("render") or [3168, 3456]
    native = film_budget(render)
    fact("film_budget", f"motion-probe.exe at {render[0]}x{render[1]}: at most {native} frames (both eyes, native, 2 GiB); "
                        f"film-probe.exe at half size, left eye: {(2 * 1024 ** 3) // ((render[0] // 2) * (render[1] // 2) * 4)} frames")
    if not FILM_PROBE.exists():
        raise NotReady(f"{FILM_PROBE} missing (build it: powershell -File {HERE / 'build-film.ps1'})")
    need_time("the film self-test", 15)
    folder = SHOTS / safe(a.owner) / "film-selftest"
    folder.mkdir(parents=True, exist_ok=True)
    for old in folder.glob("*"):
        old.unlink()
    prefix = folder / "t"
    began = time.monotonic()
    r = run_probe([str(FILM_PROBE), str(prefix), str(a.film_frames), "2", "2", "left", "85"], child_env(a.owner), folder, 60)
    took = time.monotonic() - began
    if r.hung_at_exit:
        fact("film_probe_exit", f"film-probe wrote its summary and did not exit within {PROBE_EXIT_S:.0f} s (OpenVR shutdown): ended by the harness")
    got = sorted(folder.glob("t-*-left.jpg"))
    summary = [l for l in r.stdout.splitlines() if l.startswith("{\"frames\"")]
    if r.returncode or len(got) != a.film_frames:
        raise NotReady(f"film self-test failed: exit {r.returncode}, {len(got)}/{a.film_frames} frames, {r.stderr.strip()[:200]}")
    s = json.loads(summary[-1]) if summary else {}
    size = sum(p.stat().st_size for p in got)
    for p in got[1:]:
        p.unlink()
    fact("film", f"{len(got)} frames {s.get('width')}x{s.get('height')} over {s.get('sampled_s', 0):.2f} s (worst gap {s.get('worst_gap_s', 0) * 1000:.0f} ms), "
                 f"{size // 1024} KB, {took:.1f} s with encoding; kept {got[0]}")


def write_state(owner, data):
    STATE.mkdir(parents=True, exist_ok=True)
    (STATE / f"{safe(owner)}.json").write_text(json.dumps(data, indent=1), encoding="utf-8")


def read_state(owner):
    try:
        return json.loads((STATE / f"{safe(owner)}.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}


def turns_line(owner, start, end, result, left):
    line = f"{utc(end)} {owner} start {utc(start) if start else '?'} end {utc(end)} held {round((end - start) / 60, 1) if start else '?'} min | {result} | left: {left}\n"
    with open(TURNS_LOG, "a", encoding="utf-8") as f:
        f.write(line)
    return line.strip()


def release(owner, result, start):
    """The sandbox's own end of turn, then one line to turns.log."""
    try:
        r = sandbox.release_turn(owner)
    except Exception as error:
        r = {"error": str(error)[:200]}
    n = r.get("neutral") or {}
    menus = n.get("menus") or {}
    st = status() or {}
    v = st.get("vrchat") or {}
    worn = None
    if v.get("pid"):
        try:
            worn, _ = avatar_facts(v["pid"])
        except Exception:
            pass
    app = r.get("app")
    left = (f"VRChat {v.get('pid') or 'NOT running'}, avatar {worn}, app {'stopped' if app else 'none'}, "
            f"main menu {menus.get('main_menu', '?')}, quick menu {menus.get('quick_menu', '?')}, "
            f"{'start poses, inputs released, camera off' if n.get('inputs_released') else 'clean-up not confirmed: ' + str(r)[:120]}")
    return r, turns_line(owner, start, time.time(), result, left)


# ---- commands ---------------------------------------------------------------------------------------------------

def child_env(owner):
    """The environment of every program the preflight itself starts (film probe, OCR): the stream's stand-in account
    (openvr's private paths copy included, sandbox.app_account), checked by standin_paths; NotReady when it would still
    point at the owner's real home. The harness's own Python (sandbox.py, which handles the real files on purpose) keeps
    the real environment."""
    try:
        sandbox.app_account(owner)
        return standin_paths.environment(owner)
    except standin_paths.RealPath as error:
        raise NotReady(f"a child would get the owner's real home: {error}")


def cmd_pre(a):
    started = time.time()
    st = None
    result = None
    try:
        if eac_stuck():   # FIRST (2026-12-06): nothing is acquired, started or launched
            raise NotReady("EAC marked for deletion: reboot needed (DeleteFlag 1; every VRChat launch fails 30005). Nothing was started.")
        wear.CHILD_ENV = child_env(a.owner)   # OCR's PowerShell runs on the stand-in account too
        if not FILM_PROBE.exists() and not a.no_film:
            raise NotReady(f"{FILM_PROBE} missing")
        st, _ = step_turn(a)
        since = (((status() or {}).get("lease") or {}).get("holder") or {}).get("since")
        started = since or started
        write_state(a.owner, {"start": started, "result": "running"})
        st = step_vrchat(a, st)
        step_neutral(a, st)
        step_avatar(a, status())
        if a.respawn:
            step_respawn(a)
        logs = app_up = None
        if not a.no_app:
            logs, app_up = step_app(a)
        elif a.camera:
            raise NotReady("--camera needs the app (its log says when VRChat's camera opened)")
        if a.camera:
            step_camera(a, logs, app_up)
        else:
            pose(a.owner, "head", HEAD)
        if not a.no_film:
            step_film(a, status())
        if REAL.get("watch"):
            changed = sandbox.real_changes(REAL["watch"], REAL["since"])
            if changed:
                call(a.owner, {"action": "app_stop"})
                raise NotReady("the test app changed the owner's real " + ", ".join(changed) + " (app stopped; tell the orchestrator, repair nothing)")
            fact("real_untouched", f"{len(REAL['watch'])} watched owner files, registry values and SteamVR settings unchanged")
        result = "READY"
    except NotReady as error:
        result = f"NOT READY: {error}"
    except Exception as error:  # the sandbox refused or broke: same answer, the holder releases
        result = f"NOT READY: {type(error).__name__}: {str(error)[:300]}"
    took = time.monotonic() - T0
    FACTS["preflight_s"] = round(took)
    write_state(a.owner, {"start": started, "result": result, "facts": FACTS, "args": vars(a), "real": REAL})
    print()
    print(f"{result}  ({took:.0f} s)")
    if result == "READY":
        for k, v in FACTS.items():
            print(f"  {k}: {v}")
        return 0
    held = (((status() or {}).get("lease") or {}).get("holder") or {}).get("owner") == a.owner
    if held and not a.keep_on_fail:
        r, line = release(a.owner, result, started)
        print("released the turn at once;", line)
    elif held:
        print("you still hold the turn (--keep-on-fail): `python preflight.py post --owner", a.owner, "` when done")
    return 1


def cmd_post(a):
    s = read_state(a.owner)
    holder = ((status() or {}).get("lease") or {}).get("holder") or {}
    held = holder.get("owner") == a.owner
    # The state file belongs to this turn only when its pre started at or after the turn's grant; an older one is a past
    # turn's (it put a stale start and verdict into turns.log twice on 12-06).
    since = holder.get("since") if held else None
    if s and since and (s.get("start") or 0) < since - 5:
        s = {"start": since, "result": f"no pre this turn (the last pre, {utc(s.get('start'))}, was another turn's)"}
    elif not s and since:
        s = {"start": since}
    result = s.get("result", "no preflight")
    real = s.get("real") or {}
    if held and real.get("watch"):
        changed = sandbox.real_changes(real["watch"], real["since"])
        result += (" | REAL CHANGED: " + ", ".join(changed)) if changed else " | real untouched"
        if changed:
            print("THE TEST APP CHANGED THE OWNER'S REAL", ", ".join(changed), "- tell the orchestrator; repair nothing")
    if a.note:
        result += f" | {a.note}"
    if not held:
        line = turns_line(a.owner, s.get("start"), time.time(), result, "turn already ended (released, expired or taken over); nothing done")
        print("you hold no turn;", line)
        return 1
    r, line = release(a.owner, result, s.get("start"))
    print(json.dumps(r)[:600])
    print(line)
    if not a.keep:   # after the release: the turn's app is stopped (2026-12-07: accounts grew 2.5 GB each)
        account = sandbox.account_folder(a.owner)
        if account.is_dir():
            t = sandbox.trim_account(account)
            print(f"account trimmed: {t['freed'] / 1e9:.2f} GB freed in {account}"
                  + (f"; not trimmed: {'; '.join(t['errors'])[:300]}" if t["errors"] else ""))
    return 0 if "error" not in r else 1


def cmd_respawn(a):
    """In your held turn, any time: the avatar back at spawn (never a launch, a cold start or a VRChat close). The turn is
    kept either way."""
    try:
        if eac_stuck():
            raise NotReady("EAC marked for deletion: reboot needed")
        wear.CHILD_ENV = child_env(a.owner)
        st, _ = step_turn(a)
        f, problem = vrchat_facts(st)
        if problem:
            raise NotReady(f"no usable VRChat ({problem}); respawn never launches")
        step_respawn(a)
        import psutil
        ok, detail = wear.worn(oscquery, f["pid"], psutil.Process(f["pid"]).create_time(), a.avatar)
        if not ok:
            raise NotReady(f"respawned, but {a.avatar} is not worn ({detail}); run pre")
        fact("avatar", f"{a.avatar}: {detail}")
        result = "READY"
    except NotReady as error:
        result = f"NOT READY: {error}"
    except Exception as error:
        result = f"NOT READY: {type(error).__name__}: {str(error)[:300]}"
    print()
    print(f"{result}  ({time.monotonic() - T0:.0f} s)")
    for k, v in FACTS.items():
        print(f"  {k}: {v}")
    return 0 if result == "READY" else 1


def cmd_facts(a):
    st = status()
    if not st:
        print(json.dumps({"session": None, "note": "no shared sandbox session runs (it stops after 10 min idle); acquire starts one"}))
        return 0
    lease = st.get("lease") or {}
    print("holder:", json.dumps(lease.get("holder")), "| waiting:", lease.get("waiting"), "| shutdown in:", lease.get("shutdown_in_s"))
    print("render:", st.get("render"), "| motion-probe max frames:", film_budget(st.get("render") or [3168, 3456]))
    f, problem = vrchat_facts(st)
    print("vrchat:", json.dumps(f), "| problem:", problem or world_problem(f, a.world) if f.get("running") else problem)
    if f.get("running"):
        worn, keys = avatar_facts(f["pid"])
        print("avatar worn per VRChat's log:", worn, "| N4N0/Capture live:", keys)
    print("EAC marked for deletion:", eac_stuck())
    try:
        print("last turns:", *TURNS_LOG.read_text(encoding="utf-8").splitlines()[-5:], sep="\n  ")
    except OSError:
        pass
    return 0


def main(argv):
    p = argparse.ArgumentParser(prog="preflight.py")
    sub = p.add_subparsers(dest="cmd", required=True)
    pre = sub.add_parser("pre", help="bring the sandbox to a known state; READY or NOT READY")
    pre.add_argument("--owner", required=True, help="your lease owner name, e.g. b1207/camera-follow-2")
    pre.add_argument("--exe", help="the orbiters-desktop.exe under C:\\Users\\Enzo\\.orbiters-build\\vr-sandbox\\ to start")
    pre.add_argument("--logs", help="the app's logs folder (default: <exe folder>\\logs)")
    pre.add_argument("--avatar", required=True, help='REQUIRED, never a default: "SDK: <name>", the Build & Test avatar your turn needs, worn '
                     "by the menu path if VRChat's log shows another (the standard one: \"" + DEFAULT_AVATAR + "\")")
    pre.add_argument("--camera", action="store_true", help="open VRChat's camera in view and check 'camera reckon: opened'")
    pre.add_argument("--held", choices=("left", "right"), help="with --camera: that grip takes the camera, checked in the log")
    pre.add_argument("--camera-settle", type=float, default=25.0, help="seconds after the app's start before the first camera gesture")
    pre.add_argument("--view-deg", type=float, default=40.0, help="how far off the head's view the opened camera may be")
    pre.add_argument("--no-app", action="store_true")
    pre.add_argument("--no-film", action="store_true")
    pre.add_argument("--film-frames", type=int, default=30)
    pre.add_argument("--no-laser", action="store_true", help="never wear the avatar by the menu path: NOT READY if not worn")
    pre.add_argument("--no-launch", action="store_true", help="never (re)launch VRChat: NOT READY instead")
    pre.add_argument("--cold-approved", help="who told you to cold-restart a wrong VRChat (closes it, costs an EAC launch), and why")
    pre.add_argument("--world", default=WORLD, help="expected world id, or 'any'")
    pre.add_argument("--acquire", action="store_true", help="take a ticket first (waits up to --wait s)")
    pre.add_argument("--wait", type=float, default=7000)
    pre.add_argument("--keep-on-fail", action="store_true", help="keep the turn on NOT READY (default: release at once)")
    pre.add_argument("--respawn", action="store_true", help="after the avatar: back to the world's spawn by the Quick Menu, proven by the view")
    rs = sub.add_parser("respawn", help="in your held turn: the avatar back at spawn by the Quick Menu (no launch, VRChat kept)")
    rs.add_argument("--owner", required=True)
    rs.add_argument("--avatar", required=True, help='the avatar that must still be worn after, e.g. "SDK: M3 edge marks"')
    rs.add_argument("--acquire", action="store_true")
    rs.add_argument("--wait", type=float, default=7000)
    post = sub.add_parser("post", help="leave the sandbox clean, release, one line to turns.log")
    post.add_argument("--owner", required=True)
    post.add_argument("--note", help="a short note for turns.log (what the turn did)")
    post.add_argument("--keep", action="store_true",
                      help="keep the stand-in account's app cache and MCB data (default: trimmed, models shared)")
    facts = sub.add_parser("facts", help="read only: the sandbox's state now")
    facts.add_argument("--world", default=WORLD)
    a = p.parse_args(argv)
    if a.cmd == "pre":
        if not a.no_app and not a.exe:
            p.error("pre needs --exe (or --no-app)")
        if a.held and not a.camera:
            p.error("--held needs --camera")
        return cmd_pre(a)
    if a.cmd == "post":
        return cmd_post(a)
    if a.cmd == "respawn":
        return cmd_respawn(a)
    return cmd_facts(a)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")   # OCR text in the lines; readers decode UTF-8
    sys.exit(main(sys.argv[1:]))
