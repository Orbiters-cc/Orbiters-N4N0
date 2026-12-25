#!/bin/bash
# A desktop without a screen on the Raspberry Pi, to look at the app's real window: labwc (Raspberry Pi OS's own window manager) drawing with
# the Pi's GPU into memory, pictures by grim, the mouse and keys through wayvnc on a socket file. All in one unit: capped memory, no swap, the lowest priority.
# Installed there as ~/n4n0-linux/bin/n4n0-desk; everything it makes is under ~/n4n0-linux/desk.
#
#   n4n0-desk start [1280x800]           n4n0-desk stop
#   n4n0-desk size 1920x1080 [scale]     n4n0-desk shot out.png
#   n4n0-desk run <name> <command...>    in that desktop, detached; its output in desk/<name>.log
#   n4n0-desk do 'click 100 200' 'key Escape' 'type hello' 'wheel 600 400 -3' 'move 5 5' 'drag 1 2 300 400' 'wait 0.5'
set -u
B=$HOME/n4n0-linux D=$B/desk U=n4n0-desk
export XDG_RUNTIME_DIR=$D/run
in_desk() { . "$D/env"; "$@"; }
case ${1:-} in
start)
  [ -e "$B/STOP" ] && exit 75
  mkdir -p "$D/run" "$D/labwc" "$D/home" && chmod 700 "$D/run"
  systemctl is-active -q $U && { echo "runs already"; exit 0; }
  [ "$(awk '/MemAvailable/{print int($2/1024)}' /proc/meminfo)" -ge 1200 ] || { echo LOW MEMORY >&2; exit 4; }
  rm -f "$D/env" "$D/run/"*
  cat >"$D/inner.sh" <<EOF
#!/bin/bash
env | grep -E '^(WAYLAND_DISPLAY|DISPLAY|DBUS_SESSION_BUS_ADDRESS|XDG_|HOME|LANG)' | sed 's/^\([^=]*\)=\(.*\)/export \1="\2"/' >$D/env
wayvnc -u $D/run/vnc >$D/vnc.log 2>&1 &
sleep infinity
EOF
  chmod +x "$D/inner.sh"
  sudo systemd-run --quiet --collect --unit=$U --uid="$(id -u)" --gid="$(id -g)" --working-directory="$D" \
    -p StandardOutput=append:"$D/desk.log" -p StandardError=append:"$D/desk.log" -p SupplementaryGroups="video render" \
    -p MemoryHigh=1500M -p MemoryMax=1700M -p MemorySwapMax=0 -p OOMScoreAdjust=900 -p CPUWeight=20 -p Nice=19 -p TasksMax=512 -p RuntimeMaxSec=3h \
    -E HOME="$D/home" -E XDG_RUNTIME_DIR="$D/run" -E XDG_CONFIG_HOME="$D/home/.config" -E XDG_CACHE_HOME="$D/home/.cache" -E XDG_DATA_HOME="$D/home/.local/share" \
    -E XDG_SESSION_TYPE=wayland -E XDG_CURRENT_DESKTOP=labwc:wlroots -E LANG=C.UTF-8 -E PATH=/usr/bin:/bin \
    -E WLR_BACKENDS=headless -E WLR_HEADLESS_OUTPUTS=1 -E WLR_LIBINPUT_NO_DEVICES=1 -E WLR_RENDER_DRM_DEVICE=/dev/dri/renderD128 \
    dbus-run-session -- labwc -C "$D/labwc" -s "$D/inner.sh" || exit 1
  for _ in $(seq 60); do [ -s "$D/env" ] && [ -S "$D/run/vnc" ] && break; sleep 0.25; done
  [ -S "$D/run/vnc" ] || { tail -n 20 "$D/desk.log" "$D/vnc.log"; exit 1; }
  "$0" size "${2:-1280x800}"
  ;;
stop) sudo systemctl stop $U ;;
size) in_desk wlr-randr --output HEADLESS-1 --custom-mode "$2" --scale "${3:-1}" ;;
shot) in_desk grim "$2" ;;
run)
  name=$2
  shift 2
  # In the desktop's own unit, for its limits: the shell moves itself there first.
  ( . "$D/env"; me=$BASHPID; echo $me | sudo tee "/sys/fs/cgroup/system.slice/$U.service/cgroup.procs" >/dev/null || exit 1
    renice -n 19 $me >/dev/null; cd "$D"; exec setsid "$@" >"$D/$name.log" 2>&1 </dev/null ) &
  echo "started $name"
  ;;
do) shift; exec python3 -I "$B/bin/n4n0-hands" "$D/run/vnc" "$@" ;;
*) sed -n '2,12p' "$0"; exit 2 ;;
esac
