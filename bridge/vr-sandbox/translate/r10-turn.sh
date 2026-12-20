#!/bin/bash
set -o pipefail  # the verdict must come from the readings check, not from the log filter
# Round 10 inside the granted turn (after `pre` READY). Every build from the same state: app stopped, the anchor back at the
# head (Hold off over OSC), respawn + board route, its app started and translating, its anchor reading (else once more), filmed.
# After fixes: the anchor fix's check (respawn away from the held anchor, the app restarted without the reset, must read).
T=$1
H=C:/Users/Enzo/.orbiters-build/night-1119/batch-1227/harness
PF=$H/sandbox-preflight
TT="python $H/translate/translate_turn.py"
VS=C:/Users/Enzo/.orbiters-build/vr-sandbox
OWNER=b1227/translate-turns
AV="SDK: M3 edge marks"
route() { ( cd $PF && python board_view.py --owner $OWNER --avatar "$AV" 2>&1 | tail -2; exit ${PIPESTATUS[0]} ) || { echo "board_view NOT READY once: again"; ( cd $PF && python board_view.py --owner $OWNER --avatar "$AV" 2>&1 | tail -2; exit ${PIPESTATUS[0]} ) || echo "board_view NOT READY twice: filming anyway"; }; }
for L in main fixes rest; do
  echo "######## $L $(date -u +%T)"
  E=$VS/b1227-tr-$L/orbiters-desktop.exe; LG=$VS/b1227-tr-$L/logs; mkdir -p $LG
  $TT hold-off 2>&1 | grep -v -i "dll\|warn"
  route
  $TT translate --exe $E --logs $LG --model $L --wait-s 60 --lines 1 2>&1 | grep -v -i "dll\|warn" | tail -3
  if ! $TT readings --logs $LG --wait-s 20 2>&1 | grep -v -i "dll\|warn"; then
    echo "READINGS: none: the anchor reset and app start once more"
    $TT hold-off 2>&1 | grep -v -i "dll\|warn"
    $TT translate --exe $E --logs $LG --model $L --wait-s 60 --lines 1 2>&1 | grep -v -i "dll\|warn" | tail -2
    $TT readings --logs $LG --wait-s 20 2>&1 | grep -v -i "dll\|warn" || echo "READINGS: STILL NONE for $L"
  fi
  $TT motions --logs $LG --out $T --label $L 2>&1 | grep -v -i "dll\|warn" | cut -c1-200
  if [ $L = fixes ]; then
    echo "######## anchor-fix check $(date -u +%T): app stopped, respawn away from the held anchor, fixes started without the reset"
    # Round 10 lesson: with the app running through the respawn it re-drops the anchor itself, and the check proves nothing.
    python -c "import sys;sys.path[:0]=[r'$H/translate',r'$H/camera-held',r'$PF'];import translate_turn as t;t.ht.Fast(t.OWNER)(action='app_stop')"
    route
    $TT translate --exe $E --logs $LG --model $L --wait-s 30 --lines 1 2>&1 | grep -v -i "dll\|warn" | tail -2
    $TT readings --logs $LG --wait-s 20 2>&1 | grep -v -i "dll\|warn" && echo "ANCHOR FIX: picked up" || echo "ANCHOR FIX: NOT picked up"
  fi
  mkdir -p $T/$L; cp $LG/translation-record-*.jsonl $LG/translate.log $LG/vr-test.log $LG/vr-test.old.log $LG/n4n0.log $T/$L/ 2>/dev/null
  grep -h "frame lead" $LG/vr-test.old.log $LG/vr-test.log 2>/dev/null | tail -2 | cut -c1-260
done
echo "######## done $(date -u +%T)"
