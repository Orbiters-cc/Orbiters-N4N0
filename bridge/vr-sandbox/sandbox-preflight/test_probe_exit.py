"""Offline: a probe that writes its summary and then hangs (round 8's film-probe in VR_Shutdown) is ended within
PROBE_EXIT_S, and a probe that exits normally keeps its exit code. No VR, no sandbox."""
import os, subprocess, sys, tempfile, time
from pathlib import Path
sys.path.insert(0, str(Path(__file__).parent))
import preflight as p

FAKE = r'''
import sys, time
print("ready", flush=True)
time.sleep(0.3)
print('{"frames":3,"width":1}', flush=True)
if sys.argv[1] == "hang":
    time.sleep(600)
sys.exit(int(sys.argv[2]))
'''


def run(mode, code):
    d = Path(tempfile.mkdtemp())
    f = d / "fake.py"
    f.write_text(FAKE)
    t = time.monotonic()
    r = p.run_probe([sys.executable, str(f), mode, str(code)], dict(os.environ), d / "out", 60, ready=lambda pr: "played")
    return r, time.monotonic() - t


r, took = run("hang", 0)
assert r.hung_at_exit and r.played == "played" and took < p.PROBE_EXIT_S + 6, (r.hung_at_exit, took)
r2, took2 = run("exit", 3)
assert not r2.hung_at_exit and r2.returncode == 3 and took2 < 5, (r2.returncode, took2)
print(f"PASSED: hung probe ended after {took:.1f} s, normal exit kept its code in {took2:.1f} s")
