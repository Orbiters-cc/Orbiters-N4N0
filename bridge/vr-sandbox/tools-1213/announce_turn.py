"""Announces each test app the running sandbox starts (its journal's turn_app), with the harness's oscannounce, until `stop_s`.
For a controller started before oscannounce was wired in. Usage: python announce_turn.py <seconds>"""
import json, sys, time
sys.path.insert(0, r"C:\Users\Enzo\.t3\worktrees\Orbiters-N4N0\t3-216c70a0-67feda7583215d77\bridge\vr-sandbox")
import oscannounce, psutil
J = r"C:\Users\Enzo\.orbiters-build\vr-sandbox\session.json"
end = time.time() + float(sys.argv[1]); current = None
def say(line): print(time.strftime('%H:%M:%S ') + line, flush=True)
while time.time() < end:
    try: app = (json.load(open(J, encoding='utf-8')).get('turn_app') or {})
    except (OSError, ValueError): app = {}
    pid = app.get('pid')
    if pid and psutil.pid_exists(pid) and (not current or current.pid != pid):
        if current: current.stop()
        current = oscannounce.Announcer(pid, sys.executable, say=say).start()
    time.sleep(2)
if current: current.stop(); time.sleep(1)
