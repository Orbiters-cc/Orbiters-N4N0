#!/bin/bash
# Held-camera film turn (2026-12-20, launch 6 of 8): A camera-solve old (main) against new, C frame-clock's clock lines.
# B hand-player is not in this hold: the stand-in's avatars carry no hand player (no N4N0/Player parameters).
# Usage: turn.sh <turn folder>   (inside the orchestrator's grant only; owner's SteamVR/VRChat/installed app closed)
set -o pipefail
T=$1; mkdir -p $T
H=C:/Users/Enzo/.orbiters-build/night-1119/batch-1227/harness
PF=$H/sandbox-preflight
SB=$(python -c "import sys;sys.path.insert(0,r'$PF');import preflight;print(preflight.SB)")
VS=C:/Users/Enzo/.orbiters-build/vr-sandbox
LEDGER=C:/Users/Enzo/.orbiters-build/night-1119/batch-1218/SANDBOX-TURNS.md
OWNER=b1227/camera-solve
AV="SDK: M3 edge marks"
KF=$H/turns/1219-0644-camera-held/kf
MAIN=$VS/b1227-hf-main/orbiters-desktop.exe; SOLVE=$VS/b1227-hf-solve/orbiters-desktop.exe; CLOCK=$VS/b1227-hf-clock/orbiters-desktop.exe
VRS="C:/Program Files (x86)/Steam/config/steamvr.vrsettings"
say() { echo "######## $(date -u +%T) $*"; }
for e in $MAIN $SOLVE $CLOCK; do [ -f $e ] || { echo "missing $e"; exit 1; }; done
if tasklist | grep -i -E "^(vrchat|vrserver|vrmonitor)" ; then echo "a VR process runs: not started"; exit 1; fi
ppaths() { powershell -NoProfile -Command "Get-Process orbiters* -ErrorAction SilentlyContinue | ForEach-Object { \$_.Path }"; }
ppaths > $T/orbiters.before; if grep -v -i "orbiters-build" $T/orbiters.before | grep -q .; then echo "the installed Orbiters app runs: not started"; cat $T/orbiters.before; exit 1; fi
python $PF/turncheck.py --launches 1 --exe "$MAIN" --avatar "$AV" > $T/turncheck.log 2>&1
grep -q "READY to ask for a turn" $T/turncheck.log || { echo "turncheck NOT READY"; tail -5 $T/turncheck.log; exit 1; }
cp "$VRS" $T/steamvr.vrsettings.before; sha256sum "$VRS" | cut -c1-12 > $T/vrsettings.before.sha
tasklist > $T/procs.before
echo "$OWNER $(date -u +%FT%H:%M) START turn granted by orchestrator (camera-solve round 3, old main 5636a861a (nightly.21) vs new $(git -C C:/Users/Enzo/.orbiters-build/night-1119/batch-1227/wt-camera-solve rev-parse --short HEAD) (app from e7e696b58), frame-clock $(git -C C:/Users/Enzo/.orbiters-build/night-1119/batch-1227/wt-frame-clock rev-parse --short HEAD); held right, filmed; dry run before VRChat; one launch, profile 1; owner's SteamVR/VRChat/installed app closed; vrsettings before $(cat $T/vrsettings.before.sha))" >> $LEDGER
# Precondition, before any VRChat launch (SteamVR's sandbox session only, no EAC launch): each staged app started, the calibration
# check turned on over its own link (calswitch.py; a start clears the switch since nightly.9), and its "calibration check: recording"
# line seen. Any app that does not record ends the turn here, VRChat never launched.
say "acquire (SteamVR only) and dry run"
python $SB/sandbox.py acquire --owner $OWNER --wait 1800 > $T/acquire.log 2>&1 || { echo "ACQUIRE FAILED"; tail -3 $T/acquire.log; echo "$OWNER $(date -u +%FT%H:%MZ) - FINISHED. acquire failed, nothing started: $(tail -1 $T/acquire.log | cut -c1-160)" >> $LEDGER; exit 1; }
dry_ok=1
for e in $MAIN $SOLVE $CLOCK; do
  L=$(dirname $e)/logs
  python $SB/sandbox.py call --owner $OWNER "{\"action\":\"app\",\"app_exe\":\"$(cygpath -m $e)\",\"logs\":\"$(cygpath -m $L)\"}" >> $T/dry.log 2>&1
  if python $H/camera-held/calswitch.py on --exe "$e" --logs "$L" --wait-s 60 >> $T/dry.log 2>&1; then echo "dry: $e records"; else echo "dry: $e DOES NOT RECORD"; dry_ok=0; fi
  # 2026-12-21: a head held still was read as taken off 10 s after the last move and the app paused for the rest of each run.
  # Proven here once, from SteamVR's own activity level (the app logs it only once VRChat runs): the sway alone keeps the
  # headset in use for 25 s, and a still head times out (the control). A larger sway is tried if the first is not enough.
  if [ $dry_ok = 1 ] && [ $e = $MAIN ]; then
    if python $H/camera-held/held_film.py awake-check --kf $KF --owner $OWNER --logs "$L" --scale-out $T/sway-scale >> $T/dry.log 2>&1; then echo "dry: headset stays in use with the sway x$(cat $T/sway-scale)"; else echo "dry: HEADSET READ AS TAKEN OFF with the sway (or the reading failed)"; dry_ok=0; fi
  fi
  python $SB/sandbox.py call --owner $OWNER '{"action":"app_stop"}' >> $T/dry.log 2>&1; sleep 2
  [ $dry_ok = 1 ] || break
done
if [ $dry_ok != 1 ]; then
  ( cd $PF && python preflight.py post --owner $OWNER --note "dry run failed: a test app did not record; VRChat not launched" > $T/post.log 2>&1 )
  python $SB/sandbox.py shutdown --owner $OWNER --approved "orchestrator turn $(date +%H:%M): dry run failed, VRChat never launched" > $T/shutdown.log 2>&1
  echo "$OWNER $(date -u +%FT%H:%MZ) - FINISHED. Dry run failed before any VRChat launch (see dry.log); SteamVR session only, approved shutdown." >> $LEDGER
  exit 1
fi
say "pre"
( cd $PF && python preflight.py pre --owner $OWNER --exe "$MAIN" --avatar "$AV" --camera > $T/pre.log 2>&1 )
if ! grep -q "^READY" $T/pre.log; then
  echo "PRE NOT READY"; tail -8 $T/pre.log
  # pre releases the turn but leaves SteamVR and the launched VRChat running (2026-12-21 03:29): approved shutdown, then the checks.
  python $SB/sandbox.py shutdown --owner $OWNER --approved "orchestrator turn $(date +%H:%M): pre NOT READY, end of turn" > $T/shutdown.log 2>&1
  for i in $(seq 1 45); do tasklist | grep -qi -E "^(vrserver|vrchat)" || break; sleep 2; done; sleep 5
  cmp -s "$VRS" $T/steamvr.vrsettings.before && v="vrsettings byte-identical $(sha256sum "$VRS" | cut -c1-12)" || v="VRSETTINGS DIFFER after $(sha256sum "$VRS" | cut -c1-12)"
  echo "$v; left: $(tasklist | grep -ci -E '^(vrchat|vrserver|vrmonitor)') VR processes"
  echo "$OWNER $(date -u +%FT%H:%MZ) - FINISHED. pre NOT READY ($(grep -a 'NOT READY' $T/pre.log | tail -1 | cut -c1-160)); approved shutdown; $v." >> $LEDGER
  exit 1
fi
say "pre READY"
python $H/camera-held/held_film.py turn --kf $KF --owner $OWNER --out $T --budget-s 1080 --sway-scale $(cat $T/sway-scale) \
  --run main:slow=$MAIN --run solve:slow=$SOLVE --run main:fast=$MAIN --run solve:fast=$SOLVE --run clock:fast=$CLOCK 2>&1 | tee $T/film.log
say "post"
( cd $PF && python preflight.py post --owner $OWNER --note "camera-solve r3 + frame-clock: 5 recordings held right, filmed" > $T/post.log 2>&1 ); tail -3 $T/post.log
python $SB/sandbox.py shutdown --owner $OWNER --approved "orchestrator turn $(date +%H:%M): end of turn" > $T/shutdown.log 2>&1; tail -3 $T/shutdown.log
# SteamVR writes its settings while it exits and the restore follows: wait for vrserver to end (up to 90 s).
for i in $(seq 1 45); do tasklist | grep -qi "^vrserver" || break; sleep 2; done; sleep 5
sha256sum "$VRS" | cut -c1-12 > $T/vrsettings.after.sha
cmp -s "$VRS" $T/steamvr.vrsettings.before && echo "vrsettings byte-identical $(cat $T/vrsettings.after.sha)" || echo "VRSETTINGS DIFFER before $(cat $T/vrsettings.before.sha) after $(cat $T/vrsettings.after.sha)"
tasklist | grep -i -E "^(vrchat|vrserver|vrmonitor)" > $T/procs.after; ppaths > $T/orbiters.after; echo "orbiters processes after:"; cat $T/orbiters.after; echo "left after: $(wc -l < $T/procs.after) VR/Orbiters processes"; cat $T/procs.after
echo "$OWNER $(date -u +%FT%H:%MZ) - FINISHED. turn.sh ran to the end; $(cat $T/vrsettings.after.sha) after; $(wc -l < $T/procs.after) VR processes left (see $T)." >> $LEDGER
say "scoring (offline, after the shutdown)"
python $H/camera-held/held_film.py sheets --out $T --labels main,solve,clock > $T/sheets.log 2>&1
python $H/camera-held/film_offsets.py table --turn $T --labels main,solve,clock > $T/film-offsets.txt 2>&1; grep -v -i "warn\|dll" $T/film-offsets.txt
python C:/Users/Enzo/.orbiters-build/night-1119/batch-1227/camera-solve/score_d.py $T > $T/score-d.txt 2>&1
say "done"
