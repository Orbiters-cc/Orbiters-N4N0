#!/bin/bash
# Frame clock 2 against main nightly.22 (prepared 2026-12-21, one launch, only inside the orchestrator's grant): the sandbox render
# target 2.6x the pixels (3405 x 3715, inside the stock driver's 4096 cap: no driver swap) so VRChat runs near 38 fps alone, and a GPU
# load beside it (fpshold.py, its rate now records a second) holds 35 and then 20 fps. The rate is proven first (60 s watch); if it is
# not held, no measuring runs. Restore of render-target.txt with hashes at the end, whatever the exit.
# Usage: turn-clock2.sh <turn folder>   (owner's SteamVR/VRChat/installed app closed)
set -o pipefail
T=$1; mkdir -p $T
H=$HOME/.orbiters-build/night-1119/batch-1227/harness
PF=$H/sandbox-preflight
SB=$(python -c "import sys;sys.path.insert(0,r'$PF');import preflight;print(preflight.SB)")
VS=$HOME/.orbiters-build/vr-sandbox
LEDGER=$HOME/.orbiters-build/night-1119/batch-1218/SANDBOX-TURNS.md
OWNER=b1227/camera-solve
AV="SDK: M3 edge marks"
KF=$H/turns/1219-0644-camera-held/kf      # the awake check's pose
KFA=$H/turns/kf-around
MAIN=$VS/b1227-hf-main22/orbiters-desktop.exe; CLOCK=$VS/b1227-hf-clock2/orbiters-desktop.exe
VRS="C:/Program Files (x86)/Steam/config/steamvr.vrsettings"
say() { echo "######## $(date -u +%T) $*"; }
DRV=$VS/driver/bin/win64/driver_orbiters_sandbox.dll; RT=$VS/render-target.txt   # the driver is only hashed, never swapped
RT_NEW="3405 3715"
for e in $MAIN $CLOCK; do [ -f $e ] || { echo "missing $e"; exit 1; }; done
if tasklist | grep -i -E "^(vrchat|vrserver|vrmonitor)" ; then echo "a VR process runs: not started"; exit 1; fi
ppaths() { powershell -NoProfile -Command "Get-Process orbiters* -ErrorAction SilentlyContinue | ForEach-Object { \$_.Path }"; }
ppaths > $T/orbiters.before; if grep -v -i "orbiters-build" $T/orbiters.before | grep -q .; then echo "the installed Orbiters app runs: not started"; cat $T/orbiters.before; exit 1; fi
python $PF/turncheck.py --launches 1 --exe "$MAIN" --avatar "$AV" > $T/turncheck.log 2>&1
grep -q "READY to ask for a turn" $T/turncheck.log || { echo "turncheck NOT READY"; tail -5 $T/turncheck.log; exit 1; }
cp "$VRS" $T/steamvr.vrsettings.before; sha256sum "$VRS" | cut -c1-12 > $T/vrsettings.before.sha
# The driver and its render target for this turn only: kept, swapped, put back by the trap whatever the exit (after SteamVR ends).
cp "$DRV" $T/driver.before.dll; cp "$RT" $T/render-target.before.txt
sha256sum "$DRV" | cut -c1-12 > $T/driver.before.sha; sha256sum "$RT" | cut -c1-12 > $T/render-target.before.sha
restore() {
  for i in $(seq 1 60); do tasklist | grep -qi -E "^(vrserver|vrcompositor)" || break; sleep 2; done
  cp $T/driver.before.dll "$DRV" && cp $T/render-target.before.txt "$RT"
  d=$(sha256sum "$DRV" | cut -c1-12); r=$(sha256sum "$RT" | cut -c1-12)
  if [ "$d" = "$(cat $T/driver.before.sha)" ] && [ "$r" = "$(cat $T/render-target.before.sha)" ]; then
    echo "restored: driver $d, render-target $r ($(cat "$RT")), both as before" | tee $T/restore.txt
  else
    echo "RESTORE MISMATCH: driver $d (before $(cat $T/driver.before.sha)), render-target $r (before $(cat $T/render-target.before.sha))" | tee $T/restore.txt
  fi
}
trap restore EXIT
printf '%s\n' "$RT_NEW" > "$RT"
echo "swapped in: driver $(sha256sum "$DRV" | cut -c1-12) (stock, unchanged), render-target '$(cat "$RT")'" | tee $T/swap.txt
tasklist > $T/procs.before
echo "$OWNER $(date -u +%FT%H:%M) START turn granted by orchestrator (frame clock 2: main $(git -C $HOME/.orbiters-build/night-1119/batch-1227/wt-turn-main rev-parse --short HEAD) (nightly.22) against clock2 $(git -C $HOME/.orbiters-build/night-1119/batch-1227/wt-frame-clock2 rev-parse --short HEAD) at ~35 and ~20 fps, render target 3405x3715 + GPU load; held right, filmed; dry run before VRChat; one launch, profile 1; owner's SteamVR/VRChat/installed app closed; vrsettings before $(cat $T/vrsettings.before.sha))" >> $LEDGER
# Precondition, before any VRChat launch (SteamVR's sandbox session only, no EAC launch): each staged app started, the calibration
# check turned on over its own link (calswitch.py; a start clears the switch since nightly.9), and its "calibration check: recording"
# line seen. Any app that does not record ends the turn here, VRChat never launched.
say "acquire (SteamVR only) and dry run"
python $SB/sandbox.py acquire --owner $OWNER --wait 1800 > $T/acquire.log 2>&1 || { echo "ACQUIRE FAILED"; tail -3 $T/acquire.log; echo "$OWNER $(date -u +%FT%H:%MZ) - FINISHED. acquire failed, nothing started: $(tail -1 $T/acquire.log | cut -c1-160)" >> $LEDGER; exit 1; }
dry_ok=1
for e in $MAIN $CLOCK; do
  L=$(dirname $e)/logs
  python $SB/sandbox.py call --owner $OWNER "{\"action\":\"app\",\"app_exe\":\"$(cygpath -m $e)\",\"logs\":\"$(cygpath -m $L)\"}" >> $T/dry.log 2>&1
  if python $H/camera-held/calswitch.py on --exe "$e" --logs "$L" --wait-s 60 >> $T/dry.log 2>&1; then echo "dry: $e records"; else echo "dry: $e DOES NOT RECORD"; dry_ok=0; fi
  # 2026-12-21: a head held still was read as taken off 10 s after the last move and the app paused for the rest of each run.
  # Proven here once, from SteamVR's own activity level (the app logs it only once VRChat runs): the sway alone keeps the
  # headset in use for 25 s, and a still head times out (the control). A larger sway is tried if the first is not enough.
  if [ $dry_ok = 1 ] && [ $e = $MAIN ]; then
    if python $H/camera-held/held_film.py awake-check --kf $KF --owner $OWNER --logs "$L" --scale-out $T/sway-scale >> $T/dry.log 2>&1; then echo "dry: headset stays in use with the sway x$(cat $T/sway-scale)"; else echo "dry: HEADSET READ AS TAKEN OFF with the sway (or the reading failed)"; dry_ok=0; fi
  fi
  if [ $dry_ok = 1 ] && [ $e = $MAIN ]; then
    # The frame-rate hold reads VRChat's rate from SteamVR's compositor timings (ctypes): proven readable before VRChat.
    if python $H/camera-held/fpshold.py probe >> $T/dry.log 2>&1; then echo "dry: compositor timings readable"; else echo "dry: COMPOSITOR TIMINGS NOT READABLE"; dry_ok=0; fi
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
# The GPU load beside VRChat (idle until asked), then the rate proven at 20 (the harder one) for 60 s with the head swaying.
echo 20 > $T/fps-target
python $H/camera-held/fpshold.py run --target-file $T/fps-target --log $T/fps.jsonl --stop-file $T/fps.stop --seconds 1500 > $T/fpshold.out 2>&1 &
FH=$!
held=1
for i in 1 2; do   # up to 2 minutes for the controller to settle
  python $H/camera-held/held_film.py sway --kf $KF --owner $OWNER --seconds 70 > $T/sway.log 2>&1 &
  SW=$!
  python $H/camera-held/fpshold.py watch --seconds 60 --out $T/rate-watch.json > $T/rate-watch.txt 2>&1; held=$?
  wait $SW; cat $T/rate-watch.txt
  [ $held = 0 ] && break
done
if [ $held = 0 ]; then
  say "rate held: the runs (35 first, then 20)"
  python $H/camera-held/held_film.py turn --kf $KFA --owner $OWNER --out $T --budget-s 1140 --sway-scale $(cat $T/sway-scale) --film-scale auto \
    --fps-file $T/fps-target --fps-log $T/fps.jsonl --fps-settle-s 60 \
    --run main35:slow@35=$MAIN --run clock35:slow@35=$CLOCK --run main20:slow@20=$MAIN --run clock20:slow@20=$CLOCK 2>&1 | tee $T/film.log
else
  say "RATE NOT HELD in 2 minutes: no measuring runs (fps.jsonl and rate-watch.json kept)"
fi
echo 0 > $T/fps-target; touch $T/fps.stop; wait $FH; tail -2 $T/fpshold.out
say "post"
( cd $PF && python preflight.py post --owner $OWNER --note "frame clock 2 against main nightly.22 at ~35 and ~20 fps" > $T/post.log 2>&1 ); tail -3 $T/post.log
python $SB/sandbox.py shutdown --owner $OWNER --approved "orchestrator turn $(date +%H:%M): end of turn" > $T/shutdown.log 2>&1; tail -3 $T/shutdown.log
# SteamVR writes its settings while it exits and the restore follows: wait for vrserver to end (up to 90 s).
for i in $(seq 1 45); do tasklist | grep -qi "^vrserver" || break; sleep 2; done; sleep 5
restore; trap - EXIT
sha256sum "$VRS" | cut -c1-12 > $T/vrsettings.after.sha
cmp -s "$VRS" $T/steamvr.vrsettings.before && echo "vrsettings byte-identical $(cat $T/vrsettings.after.sha)" || echo "VRSETTINGS DIFFER before $(cat $T/vrsettings.before.sha) after $(cat $T/vrsettings.after.sha)"
tasklist | grep -i -E "^(vrchat|vrserver|vrmonitor)" > $T/procs.after; ppaths > $T/orbiters.after; echo "orbiters processes after:"; cat $T/orbiters.after; echo "left after: $(wc -l < $T/procs.after) VR/Orbiters processes"; cat $T/procs.after
echo "$OWNER $(date -u +%FT%H:%MZ) - FINISHED. turn-clock2.sh ran to the end; $(cat $T/vrsettings.after.sha) after; $(cat $T/restore.txt); $(wc -l < $T/procs.after) VR processes left (see $T)." >> $LEDGER
say "scoring (offline, after the shutdown)"
python $H/camera-held/vrchat_rate.py --turn $T > $T/vrchat-rate.txt 2>&1; cat $T/vrchat-rate.txt
[ -f $T/held-film.json ] || { say "done (no runs)"; exit 0; }
python $H/camera-held/held_film.py sheets --out $T --labels main35,clock35,main20,clock20 > $T/sheets.log 2>&1
python $H/camera-held/film_offsets.py table --turn $T --labels main35,clock35,main20,clock20 > $T/film-offsets.txt 2>&1; grep -v -i "warn\|dll" $T/film-offsets.txt
python $H/camera-held/around_fit.py --turn $T --kf $KFA --labels main35,clock35,main20,clock20 --png $T/around-fit.png > $T/around-fit.txt 2>&1; grep -v -i "warn\|dll\|^C:" $T/around-fit.txt
say "done"
