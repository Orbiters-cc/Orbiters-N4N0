"""Live proof (2026-12-07, orchestrator after near17): exactly what near17.sh runs for its start, in ONE own turn, from
where the avatar stands: sandbox acquire, `preflight.py pre --no-app --avatar M3 --no-launch --no-laser --keep-on-fail`,
then 3x the board_view.py command line (respawn + route + gate, default yaw), a release build's app started on the
stand-in account and stopped between them (as live.py does between builds), then post. 3/3 READY releases near17.
  python -u test_near17_start.py > runs/near17start.log 2>&1"""
import subprocess
import sys
import time
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import preflight as p  # noqa: E402

OWNER = "b1207/sandbox-preflight"
AV = "SDK: M3 edge marks"
SB = Path(r"C:/Users/Enzo/.t3/worktrees/Orbiters-N4N0/t3-216c70a0-67feda7583215d77/bridge/vr-sandbox")
EXE = r"C:/Users/Enzo/.orbiters-build/vr-sandbox/b1206-anchor/after-release12/orbiters-desktop.exe"
LOGS = r"C:/Users/Enzo/.orbiters-build/vr-sandbox/b1207-boardview-logs"


def run(args, **kw):
    print("$", " ".join(str(a) for a in args), flush=True)
    r = subprocess.run([str(a) for a in args], capture_output=True, text=True, encoding="utf-8", errors="replace", **kw)
    print(r.stdout[-3000:], r.stderr[-1500:], flush=True)
    return r


while '"granted": true' not in run([sys.executable, "sandbox.py", "acquire", "--owner", OWNER, "--wait", "1800"], cwd=SB).stdout:
    print("still waiting", time.ctime(), flush=True)
print("granted", time.ctime(), flush=True)
results = []
pre = run([sys.executable, HERE / "preflight.py", "pre", "--owner", OWNER, "--no-app", "--avatar", AV, "--no-launch", "--no-laser",
           "--keep-on-fail"])
if pre.returncode != 0:
    results.append("pre NOT READY")
else:
    for i in range(1, 4):
        r = run([sys.executable, HERE / "board_view.py", "--owner", OWNER, "--avatar", AV])
        verdict = next((l for l in r.stdout.splitlines() if l.startswith(("READY", "NOT READY"))), "no verdict")
        start = next((l for l in r.stdout.splitlines() if l.startswith("BOARD START")), "")
        results.append(f"{i}: {verdict[:220]} {start}")
        print(results[-1], flush=True)
        if i < 3:   # the next build's app, as live.py starts it, then stopped before the next board_view
            a = p.call(OWNER, {"action": "app", "app_exe": EXE, "logs": LOGS})
            problem = p.sandbox.app_account_problem(a["app_pid"], a.get("account")) if a.get("account") else "no stand-in account"
            print(f"app pid {a.get('app_pid')} on {a.get('account')}: {problem or 'stand-in checked'}", flush=True)
            time.sleep(20)
            p.call(OWNER, {"action": "app_stop"})
ok = sum(": READY" in r for r in results)
note = f"near17 start proof {ok}/3: " + " / ".join(results)
run([sys.executable, HERE / "preflight.py", "post", "--owner", OWNER, "--note", note[:900]])
print(note, flush=True)
