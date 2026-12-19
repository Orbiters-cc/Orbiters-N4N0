#!/bin/bash
T=C:/Users/Enzo/.orbiters-build/night-1119/batch-1213/tools; R=C:/Users/Enzo/.orbiters-build/sota/target-desktop/release; V=C:/Users/Enzo/.orbiters-build/vr-sandbox
copyout() { mkdir -p "$1/logs"; cp $R/orbiters-desktop.exe $R/orbiters_desktop.pdb $R/onnxruntime*.dll "$1/"; cp $V/b1213-tools-release/vcruntime140*.dll "$1/"; echo "copied to $1 $(date +%T)"; }
until grep -q "^DONE" $T/rel-main.log; do sleep 15; done; grep "^DONE" $T/rel-main.log
grep -q "^DONE 0" $T/rel-main.log && copyout $V/b1213-main-release
until grep -q "^DONE" $T/rel5.log; do sleep 15; done; grep "^DONE" $T/rel5.log
grep -q "^DONE 0" $T/rel5.log && copyout $V/b1213-tools-r5
