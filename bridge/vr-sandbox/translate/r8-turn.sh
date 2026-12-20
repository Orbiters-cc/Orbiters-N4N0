#!/bin/bash
# Round 8 inside the granted turn (after `pre` READY): per build, the board by board_view's route, translate, the motions filmed.
T=$1
H=C:/Users/Enzo/.orbiters-build/night-1119/batch-1227/harness
PF=$H/sandbox-preflight
VS=C:/Users/Enzo/.orbiters-build/vr-sandbox
OWNER=b1227/translate-turns
AV="SDK: M3 edge marks"
for L in main fixes rest; do
  echo "######## $L $(date -u +%T)"
  NR=; [ $L = main ] && NR=--no-respawn   # a fresh launch stands at spawn; later builds respawn (that makes the spawn reference)
  E=$VS/b1227-tr-$L/orbiters-desktop.exe; LG=$VS/b1227-tr-$L/logs; mkdir -p $LG
  ( cd $PF && python board_view.py --owner $OWNER --avatar "$AV" $NR 2>&1 | tail -3; exit ${PIPESTATUS[0]} ) || { echo "board_view NOT READY once: again"; ( cd $PF && python board_view.py --owner $OWNER --avatar "$AV" $NR 2>&1 | tail -3; exit ${PIPESTATUS[0]} ) || echo "board_view NOT READY twice: filming anyway"; }
  python $H/translate/translate_turn.py translate --exe $E --logs $LG --model $L --wait-s 90 2>&1 | tail -8
  python $H/translate/translate_turn.py motions --logs $LG --out $T --label $L 2>&1 | grep -v -i "dll\|warn" | cut -c1-260
  mkdir -p $T/$L; cp $LG/translation-record-*.jsonl $LG/translate.log $LG/vr-test.log $LG/n4n0.log $T/$L/ 2>/dev/null
  grep -h "frame lead" $LG/vr-test.log 2>/dev/null | tail -3
done
echo "######## done $(date -u +%T)"
