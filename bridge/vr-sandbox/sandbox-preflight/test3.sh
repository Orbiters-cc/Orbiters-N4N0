#!/bin/bash
# Test turn 3 (after the 14:30 correction): the avatar is verified by VRChat's log + unique parameter and worn by the menu path
# (OCR-picked tile); camera held left; film; post.
cd "$(dirname "$0")"
O=b1207/sandbox-preflight
EXE=C:/Users/Enzo/.orbiters-build/vr-sandbox/b1207-n10/orbiters-desktop.exe
LOGS=C:/Users/Enzo/.orbiters-build/vr-sandbox/preflight-logs
echo "== $(date +%T) pre"
python preflight.py pre --owner $O --exe $EXE --logs $LOGS --camera --held left --acquire 2>&1 | grep -v "numpy\|openblas\|warnings.warn"
rc=${PIPESTATUS[0]}
echo "== $(date +%T) pre exit $rc"
if [ $rc -eq 0 ]; then
  python preflight.py post --owner $O --note "preflight test turn 3 (menu wear by OCR, log-verified)"
fi
echo "== $(date +%T) VRChat's own log:"
grep -a "Switching Orbiters to avatar" "$(ls -t /c/Users/Enzo/AppData/LocalLow/VRChat/VRChat/output_log_*.txt | head -1)" | tail -4
echo "== $(date +%T) done"
