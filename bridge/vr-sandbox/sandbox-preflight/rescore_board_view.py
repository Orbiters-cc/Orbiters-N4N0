"""Offline re-score (2026-12-07) of every board_view run's final picture (shots/b1207_sandbox-preflight/board-view-HHMMSS*:
the last end-of-route turn fix, else the route view, else the bare picture of the first version) against the gate in
board_view.judge, at the reading yaw given (default board_view.READ_YAW).
Runs that never reached a board picture (respawn failures before its fix) are listed in runs/boardview1-2.log."""
import re
import sys
from collections import defaultdict
from pathlib import Path

import cv2

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import board_view as bv  # noqa: E402

yaw = float(sys.argv[1]) if len(sys.argv) > 1 else bv.READ_YAW
ref = cv2.imread(str(bv.REFERENCE))
shots = HERE / "shots" / "b1207_sandbox-preflight"
runs = defaultdict(list)
for f in shots.glob("board-view-*.jpg"):
    m = re.fullmatch(r"board-view-(\d{6})(-route|-fix(\d))?\.jpg", f.name)
    if m:   # mid-route and yaw pictures are not the proof
        rank = 0 if not m.group(2) else 1 if m.group(2) == "-route" else 2 + int(m.group(3))
        runs[m.group(1)].append((rank, f))
ok = 0
for t in sorted(runs):
    f = max(runs[t])[1]
    j = bv.judge(ref, cv2.imread(str(f)), yaw)
    ok += j["ok"]
    print(f"{f.name}: {'PASS' if j['ok'] else 'FAIL'} scale {j['scale']} yaw {j['yaw_deg']} "
          f"box L {j['box'] and j['box']['left']} R {j['box'] and j['box']['right']} {j['why']}")
print(f"{ok}/{len(runs)} pass at head yaw {yaw}")
