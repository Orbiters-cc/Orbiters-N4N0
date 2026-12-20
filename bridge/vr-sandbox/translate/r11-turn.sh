#!/bin/bash
set -o pipefail  # the verdict must come from the readings check, not from the log filter
# Round 11 (after `pre` READY, at spawn): the anchor fix, valid: fixes drops its anchor at spawn, stops, the avatar walks the
# board route (~4.3 m, past the anchor's ~2.7 m reach), fixes starts with no reset and must read; then turn180-fast and snap
# filmed from the board. Contrast: main started at spawn with fixes' anchor left at the board (expected: no readings).
T=$1
H=C:/Users/Enzo/.orbiters-build/night-1119/batch-1227/harness
PF=$H/sandbox-preflight
TT="python $H/translate/translate_turn.py"
VS=C:/Users/Enzo/.orbiters-build/vr-sandbox
OWNER=b1227/translate-turns
AV="SDK: M3 edge marks"
F=$VS/b1227-tr-fixes; M=$VS/b1227-tr-main; mkdir -p $F/logs $M/logs
stop() { python -c "import sys;sys.path[:0]=[r'$H/translate',r'$H/camera-held',r'$PF'];import translate_turn as t;t.ht.Fast(t.OWNER)(action='app_stop')"; echo "app stopped $(date -u +%T)"; }
filt() { grep -v -i "dll\|warn"; }
echo "######## A $(date -u +%T): anchor back at the head, fixes started at spawn (drops its anchor there)"
$TT hold-off 2>&1 | filt
$TT translate --exe $F/orbiters-desktop.exe --logs $F/logs --model fixes --wait-s 8 --lines 1 2>&1 | filt | tail -1
$TT readings --logs $F/logs --wait-s 20 2>&1 | filt
stop
echo "######## B $(date -u +%T): the board route, the app stopped (the anchor stays at spawn, held)"
( cd $PF && python board_view.py --owner $OWNER --avatar "$AV" 2>&1 | tail -1 | cut -c1-200 )
echo "######## C $(date -u +%T): fixes started at the board, no reset"
$TT translate --exe $F/orbiters-desktop.exe --logs $F/logs --model fixes --wait-s 60 --lines 1 2>&1 | filt | tail -1
$TT readings --logs $F/logs --wait-s 25 2>&1 | filt && echo "ANCHOR FIX (fixes): READS" || echo "ANCHOR FIX (fixes): NO READINGS"
$TT motions --logs $F/logs --out $T --label fixes --only turn180-fast,snap 2>&1 | filt | cut -c1-160
mkdir -p $T/fixes; cp $F/logs/translation-record-*.jsonl $F/logs/translate.log $F/logs/vr-test.log $T/fixes/ 2>/dev/null
echo "######## D $(date -u +%T): main, app stopped, respawn to spawn (fixes' anchor left at the board), main started, no reset"
stop
( cd $PF && python preflight.py respawn --owner $OWNER --avatar "$AV" 2>&1 | tail -1 | cut -c1-200 )
$TT translate --exe $M/orbiters-desktop.exe --logs $M/logs --model main --wait-s 8 --lines 1 2>&1 | filt | tail -1
$TT readings --logs $M/logs --wait-s 25 2>&1 | filt && echo "MAIN: READS (the defect not shown here)" || echo "MAIN: NO READINGS (the defect)"
mkdir -p $T/main; cp $M/logs/translation-record-*.jsonl $M/logs/translate.log $M/logs/vr-test.log $T/main/ 2>/dev/null
echo "######## done $(date -u +%T)"
