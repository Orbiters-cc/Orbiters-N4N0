#!/bin/bash
# The hand-screen turn (batch 1230): main against b1230/handscreen, both staged under vr-sandbox with their commit in HEAD.txt.
# Run under gpulock.sh.
#   turn.sh rehearse <folder>   SteamVR only: hs_live.py dry, no VRChat
#   turn.sh turn <folder>       one VRChat launch, only inside the orchestrator's grant
# VRChat renders 3405x3715 (batch 1227's size: ~32-38 fps alone, held at ~20 by a GPU load); render-target.txt is put back and hashed.
set -o pipefail
MODE=$1; T=$(cygpath -m "$2"); mkdir -p $T
HS=$(cygpath -m "$(cd "$(dirname "$0")" && pwd)"); SB=$(dirname $HS); PF=$SB/sandbox-preflight
export HARNESS_DATA=${HARNESS_DATA:-C:/Users/Enzo/.orbiters-build/night-1119/batch-1227/harness/sandbox-preflight}   # reference views, turns.log
VS=C:/Users/Enzo/.orbiters-build/vr-sandbox; LEDGER=C:/Users/Enzo/.orbiters-build/night-1119/batch-1218/SANDBOX-TURNS.md
OWNER=b1230/handscreen; AV="SDK: PlayerB1217"
MAIN=$VS/b1233-hs-main/orbiters-desktop.exe; BRANCH=$VS/b1233-hs-branch/orbiters-desktop.exe
VRS="C:/Program Files (x86)/Steam/config/steamvr.vrsettings"; RT=$VS/render-target.txt; RT_NEW="3405 3715"
say() { echo "######## $(date +%T) $*"; }
sha() { sha256sum "$1" | cut -c1-12; }
ppaths() { powershell -NoProfile -Command "Get-Process orbiters* -ErrorAction SilentlyContinue | ForEach-Object { \$_.Path }"; }
# The installed Orbiters app is left as it was found: running, the sandbox closes it (its own --quit) and starts it again through
# Explorer at the end; closed, it stays closed.
busy() { tasklist | grep -i -E "^(vrchat|vrserver|vrmonitor|vrcompositor)"; }
installed() { powershell -NoProfile -Command "Get-CimInstance Win32_Process -Filter \"Name='orbiters-desktop.exe'\" | ? { \$_.ExecutablePath -notmatch 'orbiters-build' } | % { \$_.CommandLine }"; }
[ -e C:/Users/Enzo/.orbiters-build/STOP ] && { echo "STOP file"; exit 75; }
[ -e $HS/HOLD ] && { echo "HOLD: $(cat $HS/HOLD)"; exit 1; }
GPU=$(dirname $HARNESS_DATA)/gpu-load/bin/gpu-lab.exe      # the load that holds VRChat near 20 fps (2026-12-22: missing, a turn measured nothing at 20)
for e in $MAIN $BRANCH $GPU; do [ -f $e ] || { echo "missing $e"; exit 1; }; done
if busy; then echo "BUSY: a VR process runs: not started"; exit 9; fi
if [ $MODE = turn ]; then
  python $PF/turncheck.py --launches 1 --exe "$MAIN" --avatar "$AV" > $T/turncheck.log 2>&1
  grep -q "READY to ask for a turn" $T/turncheck.log || { echo "turncheck NOT READY"; tail -5 $T/turncheck.log; exit 1; }
fi
cp "$VRS" $T/steamvr.vrsettings.before; V0=$(sha "$VRS"); cp "$RT" $T/render-target.before.txt; R0=$(sha "$RT"); tasklist > $T/procs.before; installed > $T/installed.before
restore() {
  for i in $(seq 1 60); do tasklist | grep -qi -E "^(vrserver|vrcompositor)" || break; sleep 2; done
  cp $T/render-target.before.txt "$RT"; [ "$(sha "$RT")" = "$R0" ] && echo "render-target restored $R0 ($(cat "$RT"))" | tee $T/restore.txt || echo "RENDER-TARGET MISMATCH" | tee $T/restore.txt
}
trap restore EXIT
printf '%s\n' "$RT_NEW" > "$RT"
finish() {   # <what happened>
  python $SB/sandbox.py shutdown --owner $OWNER --approved "orchestrator turn $(date +%H:%M): end of turn" > $T/shutdown.log 2>&1; tail -2 $T/shutdown.log
  for i in $(seq 1 45); do tasklist | grep -qi -E "^(vrserver|vrchat)" || break; sleep 2; done; sleep 5
  restore; trap - EXIT
  # The sandbox puts vrsettings back itself, up to a minute after vrserver ends (2026-12-21 21:56): waited for, never repaired here.
  for i in $(seq 1 60); do cmp -s "$VRS" $T/steamvr.vrsettings.before && break; sleep 2; done
  cmp -s "$VRS" $T/steamvr.vrsettings.before && v="vrsettings $(sha "$VRS"), byte-identical" || v="VRSETTINGS DIFFER: $V0 before, $(sha "$VRS") after"
  n=$(tasklist | grep -ci -E "^(vrchat|vrserver|vrmonitor)")
  for i in $(seq 1 30); do installed > $T/installed.after; [ ! -s $T/installed.before ] || [ -s $T/installed.after ] && break; sleep 2; done
  was=closed; [ -s $T/installed.before ] && was=running; is=closed; [ -s $T/installed.after ] && is=running
  a="installed app: $was before, $is after"; [ $was = $is ] || a="$a (NOT AS IT WAS)"
  echo "$v; $n VR processes left; $a"; cat $T/installed.after
  echo "$OWNER $(date -u +%FT%H:%MZ) - FINISHED. $1; $v; $(cat $T/restore.txt); $n VR processes left; $a (see $T)." >> $LEDGER
}
if [ $MODE = rehearse ]; then what="rehearsal without VRChat (SteamVR only): nudges, film, both apps' OSC port"; else what="turn granted by orchestrator (hand screen: main $(cat $(dirname $MAIN)/HEAD.txt) against b1230/handscreen $(cat $(dirname $BRANCH)/HEAD.txt); one launch, profile 1; render target 3405x3715 + GPU load for ~20 fps)"; fi
echo "$OWNER $(date -u +%FT%H:%MZ) START $what; owner's SteamVR/VRChat closed, installed app $([ -s $T/installed.before ] && echo running || echo closed); vrsettings before $V0" >> $LEDGER
if [ $MODE = rehearse ]; then
  python $SB/sandbox.py acquire --owner $OWNER --wait 600 > $T/acquire.log 2>&1 || { tail -3 $T/acquire.log; finish "acquire failed, nothing measured"; exit 1; }
  timeout 420 python $HS/hs_live.py dry --owner $OWNER --out $T --app "$MAIN" --app "$BRANCH" 2>&1 | grep -v -i "warn\|\.dll" | tee $T/dry.log
  ( cd $PF && python preflight.py post --owner $OWNER --note "rehearsal, VRChat not launched" > $T/post.log 2>&1 )
  finish "Rehearsal $(tail -1 $T/dry.log); VRChat never launched"; exit 0
fi
say "pre"; T0=$SECONDS
( cd $PF && timeout 900 python preflight.py pre --owner $OWNER --acquire --wait 600 --exe "$MAIN" --avatar "$AV" > $T/pre.log 2>&1 )
if ! grep -q "^READY" $T/pre.log; then echo "PRE NOT READY"; tail -8 $T/pre.log; finish "pre NOT READY ($(grep -a 'NOT READY' $T/pre.log | tail -1 | cut -c1-200))"; exit 1; fi
B=$((1620 - (SECONDS - T0))); [ $B -gt 1200 ] && B=1200   # 30 minutes in all, post and shutdown included
say "pre READY, budget $B s"; grep -a "preflight_s\|avatar:" $T/pre.log
timeout 1330 python $HS/hs_live.py turn --owner $OWNER --out $T --main "$MAIN" --branch "$BRANCH" --budget-s $B 2>&1 | grep -v -i "warn\|\.dll" | tee $T/turn.log
say "post"
( cd $PF && python preflight.py post --owner $OWNER --note "handscreen: a cycle of pages main/branch x full/20, the frame signal, places" > $T/post.log 2>&1 ); tail -3 $T/post.log
finish "$(grep -E "^turn (MEASURED|STOPPED)" $T/turn.log | tail -1)"
grep -q "^turn MEASURED" $T/turn.log || { say "nothing to score"; exit 3; }
say "scoring"
python $HS/hs_score.py score --out $T 2>&1 | grep -v -i "warn\|\.dll" | tee $T/score.log
say "done"
