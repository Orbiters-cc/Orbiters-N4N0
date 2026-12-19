"""Live proof of board_view (one turn, no launch): 5 runs in a row, a release build's app restarted between them as the
feature turn does (on the stand-in account, checked); every picture must match the reference. Then post."""
import sys
import time
from types import SimpleNamespace

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
import board_view as bv  # noqa: E402
import preflight as p  # noqa: E402
import wear  # noqa: E402

OWNER = "b1207/sandbox-preflight"
AV = "SDK: M3 edge marks"
EXE = r"C:/Users/Enzo/.orbiters-build/vr-sandbox/b1206-anchor/after-release12/orbiters-desktop.exe"
LOGS = r"C:/Users/Enzo/.orbiters-build/vr-sandbox/b1207-boardview-logs"
a = SimpleNamespace(owner=OWNER, avatar=AV, yaw=bv.READ_YAW, acquire=True, wait=7000, no_respawn=False)
p.T0 = time.monotonic()
p.DEADLINE[0] = p.T0 + 1700
wear.CHILD_ENV = p.child_env(OWNER)
p.step_turn(a)
results = []
for run in range(1, 6):
    p.FACTS.clear()
    p.DEADLINE[0] = time.monotonic() + p.BUDGET_S
    try:
        p.call(OWNER, {"action": "app_stop"})
        results.append(f"{run}: READY {bv.board_view(a)}")
    except Exception as error:
        results.append(f"{run}: NOT READY {str(error)[:260]}")
    p.say(results[-1])
    if run < 5:   # the feature turn's app restart between builds
        r = p.call(OWNER, {"action": "app", "app_exe": EXE, "logs": LOGS})
        problem = p.sandbox.app_account_problem(r["app_pid"], r.get("account")) if r.get("account") else "no stand-in account"
        p.say(f"app (after-release12) pid {r.get('app_pid')} on {r.get('account')}: {problem or 'stand-in checked'}")
        time.sleep(20)
p.call(OWNER, {"action": "app_stop"})
ok = sum(r.split(": ", 1)[1].startswith("READY") for r in results)
note = f"board_view proof {ok}/5: " + " / ".join(r[:140] for r in results)
p.main(["post", "--owner", OWNER, "--note", note[:900]])
print(note)
