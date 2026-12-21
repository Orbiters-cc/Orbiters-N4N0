"""Offline: the head sway that keeps the sandbox's headset worn (2026-12-21: 1 mm did not; SteamVR ended the interaction 10 s after
the last move). Its size, its shape, and that the film's lead sends it at the motion's first pose until the slot."""
import math
import sys
from pathlib import Path
HERE = Path(__file__).parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE.parent / 'sandbox-preflight'))
import held_turn as ht

q0 = [0.957, -0.255, -0.134, -0.036]
n = math.sqrt(sum(x * x for x in q0))
q0 = [x / n for x in q0]
xs, pitches = [], []
for k in range(200):
    t = k * 0.01
    p, q = ht.swayed([0.0, 1.6, 0.0], q0, t)
    assert abs(sum(x * x for x in q) - 1.0) < 1e-9
    # the relative turn from q0: 2*acos(|<q0, q>|)
    d = abs(sum(a * b for a, b in zip(q0, q)))
    pitches.append(math.degrees(2 * math.acos(min(1.0, d))))
    xs.append(p[0])
assert abs(max(xs) - ht.SWAY_M) < 1e-4 and abs(min(xs) + ht.SWAY_M) < 1e-4, (min(xs), max(xs))
assert abs(max(pitches) - ht.SWAY_DEG) < 0.02, max(pitches)
assert ht.SWAY_M >= 0.005 and ht.SWAY_DEG >= 1.0, 'never back to the 1 mm that let the headset be taken off'

sent = []
clock = [0.0]
ht.sway_until(lambda **k: sent.append((clock[0], k)), ht.Track(HERE.parent / 'turns/1219-0644-camera-held/kf/stick-turn-slow.json'),
              2.0, clock=lambda: clock[0], sleep=lambda d: clock.__setitem__(0, clock[0] + d))
assert all(k['device'] == 'head' for _, k in sent) and len(sent) >= 35 and sent[-1][0] < 2.0, len(sent)
print('sway PASSED', f'{len(sent)} head poses over the 2 s lead, +-{ht.SWAY_M * 1000:.0f} mm, +-{ht.SWAY_DEG:.0f} deg')
