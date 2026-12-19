"""One SteamVR start, guarded: runs pre_far.py pre ... and kills it (and its sandbox) if SteamVR starts a third time
(start_steamvr's own Safe Mode retry may legitimately start it twice)."""
import subprocess, sys, time, psutil, datetime
PF = r"C:\Users\Enzo\.orbiters-build\night-1119\batch-1213\tools\pre_far.py"
SB = r"C:\Users\Enzo\.t3\worktrees\Orbiters-N4N0\t3-216c70a0-67feda7583215d77\bridge\vr-sandbox\sandbox.py"
PY = r"C:\Users\Enzo\miniconda3\python.exe"
log = open(r"C:\Users\Enzo\.orbiters-build\night-1119\batch-1213\tools\one_start.log", "a", buffering=1)
def say(*x): log.write(datetime.datetime.now().strftime("%H:%M:%S ") + " ".join(map(str, x)) + "\n")
pre = subprocess.Popen([PY, PF, "pre", *sys.argv[1:]], cwd=r"C:\Users\Enzo\.orbiters-build\night-1119\batch-1207\sandbox-preflight",
                       stdout=open(r"C:\Users\Enzo\.orbiters-build\night-1119\batch-1213\tools\pre-last.log", "w"), stderr=subprocess.STDOUT)
say("pre pid", pre.pid)
seen = set()
while pre.poll() is None:
    for p in psutil.process_iter(["name", "pid"]):
        if (p.info["name"] or "").lower() == "vrserver.exe" and p.info["pid"] not in seen:
            seen.add(p.info["pid"]); say("vrserver start", p.info["pid"], "count", len(seen))
    if len(seen) > 2:
        say("THIRD SteamVR start: stopping the preflight and the session")
        for c in psutil.Process(pre.pid).children(recursive=True): c.kill()
        pre.kill()
        subprocess.run([PY, SB, "shutdown", "--owner", "b1213/tools", "--approved", "guard: a third SteamVR start (one start allowed)"])
        break
    time.sleep(1)
say("pre exit", pre.poll())
