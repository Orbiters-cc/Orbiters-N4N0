#!/bin/bash
# Wheel open/close + eye capture, N rounds; after each step, is the overlay's log still moving? If not: stacks first.
T=C:/Users/Enzo/.orbiters-build/night-1119/batch-1213/tools; P=C:/Users/Enzo/miniconda3/python.exe; EXEDIR=$1; N=${2:-6}
LOG=$EXEDIR/logs/vr-test.log
opid() { powershell -NoProfile -Command "(Get-CimInstance Win32_Process -Filter \"name='orbiters-desktop.exe'\" | ? { \$_.CommandLine -like '*--overlay*' -and \$_.ExecutablePath -like '*$(basename $EXEDIR)*' } | select -First 1).ProcessId"; }
check() {
  local before=$(stat -c %Y $LOG); sleep 6; local after=$(stat -c %Y $LOG); local now=$(date +%s)
  if [ $((now - after)) -gt 5 ]; then
    local pid=$(opid | tr -d '\r'); echo "$(date +%T) STALL after $1: log last written $((now-after)) s ago, overlay pid $pid"
    [ -n "$pid" ] && $P $T/stacks.py $pid --sym "$(cygpath -w $EXEDIR)" --depth 30 > $T/live/stacks-$(date +%H%M%S).txt 2>&1 && echo "stacks saved"
    $P -c "import psutil;p=psutil.Process($pid);print('cpu',p.cpu_percent(1.0),'threads',p.num_threads())"
    return 1
  fi
  echo "$(date +%T) ok after $1"
}
for i in $(seq 1 $N); do
  $P $T/live.py call '{"action":"menu","hand":"left","menu":"close"}' >/dev/null; sleep 3
  $P $T/live.py call '{"action":"menu","hand":"left","menu":"wheel"}' >/dev/null; check "wheel open $i" || exit 2
  $P $T/live.py cap hang-$i >/dev/null 2>&1; check "capture $i" || exit 2
  $P $T/live.py call '{"action":"menu","hand":"left","menu":"close"}' >/dev/null; sleep 3
  :
done
echo "no stall in $N rounds"
