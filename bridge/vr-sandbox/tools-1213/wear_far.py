"""Batch 1213 tools: the preflight's own menu wear, with more scrolls (the demo avatar sits near the end of a long
SDK Test Avatars list). Run in my held turn, from the sandbox-preflight folder, with miniconda's python."""
import sys
import time
sys.path.insert(0, r"C:\Users\Enzo\.orbiters-build\night-1119\batch-1207\sandbox-preflight")
import preflight as pf  # noqa: E402
import wear  # noqa: E402
import psutil  # noqa: E402

OWNER = "b1213/tools"
NAME = "SDK: The 1MB Ultirex"
pid = pf.status()["vrchat"]["pid"]
created = psutil.Process(pid).create_time()
print("before:", wear.worn(pf.oscquery, pid, created, NAME))
pf.call(OWNER, {"action": "neutral"}, timeout=90)
hq = pf.qmul([1.0, 0.0, 0.0, 0.0], pf.pitch_q(-35))
try:
    wear.wear(pf.call, OWNER, pf.SHOTS / "b1213_tools_far", NAME, pf.say, hq, pf.LEFT, pf.RIGHT, pf.HEAD,
              scrolls=int(sys.argv[1]) if len(sys.argv) > 1 else 10, until=time.monotonic() + 540, create_time=created)
except Exception as error:  # noqa: BLE001
    print("wear error:", error)
for _ in range(8):
    ok, detail = wear.worn(pf.oscquery, pid, created, NAME)
    if ok:
        break
    time.sleep(1.5)
print("after:", ok, detail)
pf.call(OWNER, {"action": "neutral"}, timeout=90)
