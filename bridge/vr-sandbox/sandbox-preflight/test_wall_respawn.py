"""Live proof (2026-12-07, near17b): respawn from against the wall by the board, 3 times in one short turn, with the
current respawn.py (open_row: any menu is read for the row before being closed; one step back and retry on failure).
Each run: board_view's route to the board, then the left stick forward 2.0 s into the board's wall (as near17's runs
end: walked close until words clip), then `preflight.py respawn` (the CLI near17's board_view calls through
step_respawn). No launch, no cold acquire, VRChat never closed.
  python -u test_wall_respawn.py > runs/wallrespawn.log 2>&1"""
import subprocess
import sys
import time
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import board_view as bv  # noqa: E402
import preflight as p  # noqa: E402

OWNER = "b1207/sandbox-preflight"
AV = "SDK: M3 edge marks"
SB = Path(r"C:/Users/Enzo/.t3/worktrees/Orbiters-N4N0/t3-216c70a0-67feda7583215d77/bridge/vr-sandbox")


def run(args, **kw):
    print("$", " ".join(str(a) for a in args), flush=True)
    r = subprocess.run([str(a) for a in args], capture_output=True, text=True, encoding="utf-8", errors="replace", **kw)
    print(r.stdout[-3000:], r.stderr[-1500:], flush=True)
    return r


while '"granted": true' not in run([sys.executable, "sandbox.py", "acquire", "--owner", OWNER, "--wait", "1800"], cwd=SB).stdout:
    print("still waiting", time.ctime(), flush=True)
print("granted", time.ctime(), flush=True)
results = []
for i in range(1, 4):
    try:
        bv.route(OWNER)
        for hand in ("left", "right"):
            p.call(OWNER, {"action": "input", "device": hand, "input": "stick_touch", "value": 1})
        p.call(OWNER, {"action": "input", "device": "left", "input": "stick_y", "value": 1.0, "duration_s": 2.0}, timeout=30)
        for hand in ("left", "right"):
            p.call(OWNER, {"action": "input", "device": hand, "input": "stick_touch", "value": 0})
        time.sleep(1.0)
    except Exception as error:
        results.append(f"{i}: walk failed {error}")
        continue
    r = run([sys.executable, HERE / "preflight.py", "respawn", "--owner", OWNER, "--avatar", AV])
    verdict = next((l for l in r.stdout.splitlines() if l.startswith(("READY", "NOT READY", "respawn:"))), "no verdict")
    seen = next((l.strip() for l in r.stdout.splitlines() if "menus seen" in l), "")
    results.append(f"{i}: rc {r.returncode} {verdict[:200]} [{seen[:80]}]")
    print(results[-1], flush=True)
ok = sum(" rc 0 " in r for r in results)
note = f"wall respawn proof {ok}/3: " + " / ".join(results)
run([sys.executable, HERE / "preflight.py", "post", "--owner", OWNER, "--note", note[:900]])
print(note, flush=True)
