#!/bin/bash
# Test turn 2: the camera step (3 tries with Quick Menu toggles, settle after the app's start), held left, film; a diagnosis
# of the gesture if the camera still does not open; then post.
cd "$(dirname "$0")"
O=b1207/sandbox-preflight
EXE=C:/Users/Enzo/.orbiters-build/vr-sandbox/b1207-n10/orbiters-desktop.exe
LOGS=C:/Users/Enzo/.orbiters-build/vr-sandbox/preflight-logs
echo "== $(date +%T) pre"
python preflight.py pre --owner $O --exe $EXE --logs $LOGS --camera --held left --acquire --keep-on-fail
rc=$?
echo "== $(date +%T) pre exit $rc"
if [ $rc -ne 0 ] && grep -q "camera did not open" state/b1207_sandbox-preflight.json; then
  echo "== $(date +%T) diag"
  python diag_camera.py $O $LOGS diag 2>&1 | grep -v "numpy\|openblas\|warnings.warn"
fi
echo "== $(date +%T) post"
python preflight.py post --owner $O --note "preflight test turn 2 (nightly.10, camera)"
echo "== $(date +%T) done"
