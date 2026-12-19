"""The `camera` gesture step by step with a picture at each stage (test turn only): python diag_camera.py <owner> <logs dir> [tag]
Right B held -> picture (is VRChat's wheel open, or only ours?) -> flick 1 -> picture -> flick 2 -> picture -> B released -> picture."""
import sys
import time

import preflight as p

o, logs = sys.argv[1], sys.argv[2]
tag = sys.argv[3] if len(sys.argv) > 3 else "diag"
tail = p.LogTail(logs)
p.pose(o, "head", p.HEAD, p.pitch_q(-35), 0.3)
p.pose(o, "left", p.LEFT)
p.pose(o, "right", p.CAMERA_RIGHT)
time.sleep(0.5)
p.call(o, {"action": "input", "device": "right", "input": "b", "value": 1})
time.sleep(0.9)
print("held:", p.capture_small(o, f"{tag}-1-held"), flush=True)
p.call(o, {"action": "flick", "device": "right", "stick": [-0.866, 0.5]})
print("flick 1:", p.capture_small(o, f"{tag}-2-flick1"), flush=True)
p.call(o, {"action": "flick", "device": "right", "stick": [-0.951, 0.309]})
print("flick 2:", p.capture_small(o, f"{tag}-3-flick2"), flush=True)
p.call(o, {"action": "input", "device": "right", "input": "b", "value": 0})
time.sleep(2.0)
print("released:", p.capture_small(o, f"{tag}-4-released"), flush=True)
for line in tail.lines("camera reckon") + tail.lines("quick menu:")[-3:]:
    print(line[:200])
