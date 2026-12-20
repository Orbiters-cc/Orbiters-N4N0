#!/bin/bash
# Held-camera film turn (A camera-solve, B hand-player, C frame-clock): the four test apps, built one after another in the
# release lane, each copied at once, with the DLLs from the sandbox root.
set -o pipefail
B=C:/Users/Enzo/.orbiters-build/night-1119/batch-1227
VS=C:/Users/Enzo/.orbiters-build/vr-sandbox
EXE=C:/Users/Enzo/.orbiters-build/sota/target-desktop/release/orbiters-desktop.exe
for pair in turn-main:hf-main camera-solve:hf-solve hand-player:hf-hand frame-clock:hf-clock; do
  w=${pair%%:*}; d=${pair##*:}
  echo "== $w $(git -C $B/wt-$w rev-parse --short HEAD) $(date +%T)"
  bash C:/Users/Enzo/.orbiters-build/sota/bench/deskcargo.sh $B/wt-$w build --release -p orbiters-desktop --bin orbiters-desktop 2>&1 | grep -E "^error|Finished|REFUSED|WAITED" | tail -3 || { echo "BUILD FAILED $w"; continue; }
  D=$VS/b1227-$d; mkdir -p $D/logs
  cp $EXE $D/ && cp $VS/onnxruntime.dll $VS/onnxruntime_providers_shared.dll $VS/openvr_api.dll $D/ && echo "staged $D $(sha256sum $D/orbiters-desktop.exe | cut -c1-12) $(stat -c %y $D/orbiters-desktop.exe)"
done
