#!/bin/bash
# Test turn 1 of the preflight itself (owner b1207/sandbox-preflight), nightly.10 as the app under test.
# 1) pre --acquire --camera --held left; 2) leave traps (another avatar by OSC, the Quick Menu open, the left hand lowered);
# 3) pre again: it must undo them; 4) post.
cd "$(dirname "$0")"
O=b1207/sandbox-preflight
EXE=C:/Users/Enzo/.orbiters-build/vr-sandbox/b1207-n10/orbiters-desktop.exe
LOGS=C:/Users/Enzo/.orbiters-build/vr-sandbox/preflight-logs
SBX=C:/Users/Enzo/.t3/worktrees/Orbiters-N4N0/t3-216c70a0-67feda7583215d77/bridge/vr-sandbox/sandbox.py
echo "== $(date +%T) pre 1"
python preflight.py pre --owner $O --exe $EXE --logs $LOGS --camera --held left --acquire --keep-on-fail; rc=$?
echo "== $(date +%T) exit $rc"
echo "== $(date +%T) traps"
python - <<'EOF'
import time, preflight as p
st = p.status(); pid = st["vrchat"]["pid"]
for want in ("local:sdk_M2 world anchor", "avtr_0bf7ea0b-0849-47d5-8a2b-b0a217aa676c"):
    p.osc_send("/avatar/change", "s", want)
    for _ in range(10):
        time.sleep(1)
        worn, keys = p.avatar_facts(pid)
        if worn == want:
            break
    print("OSC /avatar/change", want, "->", worn, flush=True)
    if worn == want:
        break
O = "b1207/sandbox-preflight"
p.call(O, {"action": "input", "device": "left", "input": "grip", "value": 0})
p.call(O, {"action": "pose", "device": "left", "position": [-0.3, 0.9, -0.05], "rotation": [1, 0, 0, 0]})
p.call(O, {"action": "menu", "device": "left", "menu": "quick"})
time.sleep(2)
print("trap picture:", p.capture_small(O, "trap-qm"), flush=True)
EOF
echo "== $(date +%T) pre 2 (must undo the traps)"
python preflight.py pre --owner $O --exe $EXE --logs $LOGS --camera --keep-on-fail; rc=$?
echo "== $(date +%T) exit $rc"
echo "== $(date +%T) post"
python preflight.py post --owner $O --note "preflight test turn 1 (nightly.10)"
echo "== $(date +%T) done"
