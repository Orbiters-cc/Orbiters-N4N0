#!/bin/bash
# Waits for rel4 (b1213/tools + sandbox-osc), copies its exe out, then queues plain origin/main (+osc hook) for the hang comparison.
T=C:/Users/Enzo/.orbiters-build/night-1119/batch-1213/tools; R=C:/Users/Enzo/.orbiters-build/sota/target-desktop/release
copyout() { mkdir -p "$1"; cp $R/orbiters-desktop.exe $R/orbiters_desktop.pdb "$1/"; cp $R/onnxruntime*.dll $R/vcruntime140*.dll "$1/" 2>/dev/null; ls -la "$1" | head; }
until grep -q "^DONE" $T/rel4.log; do sleep 20; done
grep "^DONE" $T/rel4.log
grep -q "^DONE 0" $T/rel4.log || exit 1
copyout C:/Users/Enzo/.orbiters-build/vr-sandbox/b1213-tools-r4
bash C:/Users/Enzo/.orbiters-build/sota/bench/deskbg.sh $T/rel-main.log C:/Users/Enzo/.orbiters-build/night-1119/batch-1213/desk-sosc build --release -p orbiters-desktop --bin orbiters-desktop
