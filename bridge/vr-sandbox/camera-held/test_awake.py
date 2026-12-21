"""judge_awake on made-up readings: the sway kept in use, the still head going off (SteamVR's Idle 0, as on 2026-12-21, or
the app's own line), the wake bringing it back."""
import sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
import held_film as hf


def readings(sway, still, after, t0=1000.0, hold=25.0, off_at=10.0, app=None):
    seen, t = [], t0
    while t < t0 + hold:
        seen.append((t, sway)); t += 0.25
    t1 = t
    while t < t1 + off_at:
        seen.append((t, 1)); t += 0.25
    if still is not None:
        seen.append((t, still)); t += 0.25
    t2 = t
    while t < t2 + 2.0:
        seen.append((t, after)); t += 0.25
    return seen, (app(t0, t1, t2) if app else []), t0, t1, t2


def judge(*a, **k):
    return hf.judge_awake(*readings(*a, **k))


ok = True
v, f = judge(1, 0, 1); ok &= v is None and abs(f['still_off_after_s'] - 10.0) < 0.3      # Idle: the 2026-12-21 case
v, _ = judge(1, 2, 1); ok &= v is not None                                                # half-second timeout is still worn
v, _ = judge(2, 0, 1); ok &= v is None                                                    # 2 while swaying counts as worn
v, _ = judge(0, 0, 1); ok &= v and 'sway' in v                                            # taken off while swaying
v, _ = judge(1, None, 1); ok &= v and 'control' in v                                      # never goes off
v, _ = judge(1, 0, 0); ok &= v and 'wake' in v                                            # stays off after the wake
# The app's own lines alone (no probe), the dry run of 2026-12-21 03:46: off ~10 s after the sway, back at the wake.
v, f = hf.judge_awake([], [(1035.0, False), (1047.0, True)], 1000.0, 1025.0, 1046.0); ok &= v is None and f['still_off_after_s'] == 10.0
v, _ = hf.judge_awake([], [(1012.0, False), (1047.0, True)], 1000.0, 1025.0, 1046.0); ok &= v and 'sway' in v
v, _ = hf.judge_awake([], [], 0, 1, 2); ok &= v and 'no reading' in v
ev = hf.worn_events(['2026-12-21T03:46:43Z headset worn=false, menu=Closed, main=false',
                     '2026-12-21T03:46:53Z headset worn=true, menu=Closed, main=false', '2026-12-21T03:46:56Z overlay: x'])
ok &= len(ev) == 2 and ev[0][1] is False and ev[1][0] - ev[0][0] == 10.0
print('awake judge', 'PASSED' if ok else 'FAILED')
sys.exit(0 if ok else 1)
