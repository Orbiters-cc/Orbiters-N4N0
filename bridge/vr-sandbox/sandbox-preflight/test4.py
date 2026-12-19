"""Test turn 4: five consecutive `pre` runs from five starting states, each set up and checked by picture first, all expected
READY with M3 worn by VRChat's log. One line per run in turns.log ("test4 run N"), then `post` (M3 stays on).
  python test4.py [--quick]   (--quick: --no-app --no-film on every run; default: app + film on the first run only)
"""
import math
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.stdout.reconfigure(encoding="utf-8", errors="replace")   # OCR text can hold U+FFFD (test4h crashed on cp1252)
sys.path.insert(0, str(HERE))
import preflight as p  # noqa: E402
import wear  # noqa: E402

O = "b1207/sandbox-preflight"
EXE = r"C:\Users\Enzo\.orbiters-build\vr-sandbox\b1207-n10\orbiters-desktop.exe"
LOGS = r"C:\Users\Enzo\.orbiters-build\vr-sandbox\preflight-logs"
FOLDER = p.SHOTS / "b1207_sandbox-preflight" / "test4"
M2, M3 = "SDK: M2 world anchor", "SDK: M3 edge marks"
HQ = p.qmul([1.0, 0.0, 0.0, 0.0], p.pitch_q(-35))


def say(*x):
    print(time.strftime("%H:%M:%S"), *x, flush=True)


def call(owner, args, timeout=None):
    return p.sandbox.remote(args, owner=owner, timeout=timeout)


EYE = wear.Eye(call, O, FOLDER, say, p.HEAD, HQ)


def look(name):
    small, _ = EYE.capture(name)
    m, q = wear.main_box(small), wear.quick_box(small)
    return "main menu" if m else ("Quick Menu" if q else "nothing")


def press(double=False):
    call(O, {"action": "menu", "device": "left", "menu": "quick"})
    if double:
        time.sleep(0.22)
        call(O, {"action": "menu", "device": "left", "menu": "quick"})
    time.sleep(2.0)


def state(want, i):
    """Puts the sandbox's menus into `want` ("Quick Menu", "main menu", "nothing") and proves it by picture."""
    wear.poses(EYE, p.LEFT, p.RIGHT)
    seen = look(f"run{i}-before")
    for n in range(4):
        if seen == want:
            break
        if want == "nothing" or seen != "nothing":
            call(O, {"action": "neutral"}, timeout=90)
        elif want == "Quick Menu":
            press()
        else:
            try:   # the same look-and-press path the preflight uses (a double tap only toggles an open Quick Menu)
                wear.open_main_menu(EYE, p.LEFT, p.RIGHT, vrchat_created())
            except wear.WearError as error:
                say(f"run {i}: could not open the main menu for the start state: {error}")
        seen = look(f"run{i}-set{n}")
    say(f"run {i}: menus set to '{seen}' (wanted '{want}')")
    return seen


def vrchat_created():
    import psutil
    return psutil.Process(p.status()["vrchat"]["pid"]).create_time()


def worn_now():
    import psutil
    st = p.status()
    if not st.get("vrchat"):
        return "no VRChat running"
    pid = st["vrchat"]["pid"]
    s = wear.switches(psutil.Process(pid).create_time())
    return s[-1][1] if s else "default"


def wear_m2(i):
    if worn_now() == M2:
        return True
    try:
        wear.wear(call, O, FOLDER, M2, say, HQ, p.LEFT, p.RIGHT, p.HEAD, until=time.monotonic() + 360, create_time=vrchat_created())
    except Exception as error:
        say(f"run {i}: wearing M2 for the start state failed: {error}")
    for _ in range(8):
        if worn_now() == M2:
            break
        time.sleep(1.5)
    call(O, {"action": "neutral"}, timeout=90)
    say(f"run {i}: start avatar now {worn_now()}")
    return worn_now() == M2


def pre(i, label, full):
    t = time.time()
    args = [sys.executable, str(HERE / "preflight.py"), "pre", "--owner", O, "--keep-on-fail", "--avatar", M3]
    args += ["--exe", EXE, "--logs", LOGS] if full else ["--no-app", "--no-film"]
    r = subprocess.run(args, capture_output=True, text=True, encoding="utf-8", errors="replace")
    out = [x for x in r.stdout.splitlines() if x.strip()]
    for x in out:
        if "numpy" not in x and "openblas" not in x:
            print("   |", x, flush=True)
    verdict = next((x for x in reversed(out) if x.startswith("READY") or x.startswith("NOT READY")), "no verdict")
    after = worn_now()
    line = (f"{p.utc()} {O} test4 run {i} from '{label}'{'' if full else ' (--no-app --no-film)'}: {verdict} | worn per "
            f"VRChat's log: {after}\n")
    with open(p.TURNS_LOG, "a", encoding="utf-8") as f:
        f.write(line)
    say(line.strip(), f"({time.time() - t:.0f} s)")
    return verdict.startswith("READY") and after == M3


def latency():
    """Call latency of the controller (pose calls that change nothing, then one capture), for the report."""
    import statistics
    ms = []
    for _ in range(10):
        t = time.perf_counter()
        call(O, {"action": "pose", "device": "head", "position": p.HEAD, "rotation": [1, 0, 0, 0], "duration_s": 0})
        ms.append((time.perf_counter() - t) * 1000)
        time.sleep(0.3)
    t = time.perf_counter()
    EYE.capture("latency", keep=False)
    cap = (time.perf_counter() - t) * 1000
    t = time.perf_counter()
    call(O, {"action": "status"})
    st = (time.perf_counter() - t) * 1000
    line = (f"latency: pose calls min {min(ms):.0f} median {statistics.median(ms):.0f} max {max(ms):.0f} ms (10); "
            f"capture incl. PNG read {cap:.0f} ms; status {st:.0f} ms")
    say(line)
    with open(p.TURNS_LOG, "a", encoding="utf-8") as f:
        f.write(f"{p.utc()} {O} test4 {line}\n")


def main():
    quick = "--quick" in sys.argv[1:]
    say("waiting for a turn ...")
    p.sandbox.acquire_turn(O, wait_s=7000, say=lambda *x, **k: say(*x))
    t0 = time.time()
    say("turn granted; start avatar", worn_now())
    latency()
    results = []
    # 1. Quick Menu open (avatar as found); with no VRChat (a fresh session), pre launches it: the default avatar "Orbiters"
    if not p.status().get("vrchat"):
        results.append(pre(1, "no VRChat: pre launches it (default avatar Orbiters)", not quick))
    else:
        label = f"Quick Menu open, {worn_now()}"
        state("Quick Menu", 1)
        results.append(pre(1, label, not quick))
    # 2. main menu open
    label = f"main menu open, {worn_now()}"
    state("main menu", 2)
    results.append(pre(2, label, False))
    # 3. M2 worn, menus closed
    wear_m2(3)
    label = f"menus closed, {worn_now()}"
    state("nothing", 3)
    results.append(pre(3, label, False))
    # 4. M3 worn, Quick Menu closed
    label = f"Quick Menu closed, {worn_now()}"
    state("nothing", 4)
    results.append(pre(4, label, False))
    # 5. M2 worn and the Quick Menu open, if the turn has room
    if time.time() - t0 < 19 * 60:
        wear_m2(5)
        label = f"Quick Menu open, {worn_now()}"
        state("Quick Menu", 5)
        results.append(pre(5, label, False))
    else:
        say("run 5 skipped: the turn is past 19 min")
    # The tree of the worn avatar: does M3 carry the world anchor?
    import psutil
    pid = p.status()["vrchat"]["pid"]
    node, _ = p.oscquery(pid, "/avatar/parameters/N4N0/World")
    keys = sorted(((node or {}).get("CONTENTS") or {}).keys())
    say(f"worn {worn_now()}: N4N0/World in OSCQuery: {keys if node else 'ABSENT'}")
    note = f"test4: {sum(results)}/{len(results)} pre runs READY with M3 by the log; M3 left on; N4N0/World {'present ' + str(keys) if node else 'ABSENT'}"
    subprocess.run([sys.executable, str(HERE / "preflight.py"), "post", "--owner", O, "--note", note])
    say("done:", note, f"turn {(time.time() - t0) / 60:.1f} min")


if __name__ == "__main__":
    main()
