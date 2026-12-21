"""Keyframes for the owner's case, "turning around it": the held VRChat camera gone around, physically and by stick.

Seven 8 s motions in the slow half's slots (the fast slots get the same, named "-b"), names in alias.json:
- walk-half, walk-full: the camera held still at arm's length (0.44 m), the head walking a half / full circle around it while
  looking at it, the wrist turning the panel's face to the head (full circle 2.7 m in 8 s, 0.35 m/s).
- body-half, body-full: walking a half / full circle of 1.2 m radius around a point ahead, the hand holding the panel in front
  and turning with the body, the head looking at the panel (full circle 7.5 m in 8 s, 0.94 m/s: walking speed).
- stick-full: a full smooth stick turn (VRChat's default speed, full push ~200 deg/s for 1.8 s) while the hand moves (8 cm, 5 cm).
- stick-turn, sideways: the earlier turn's stick-turn-slow and sideways-slow (the control: held in every build at 66 fps).

    python make_around.py --from <earlier kf> --out <kf-around>
"""
import argparse
import json
import math
import shutil
from pathlib import Path

STEP, SLOT_S = 0.05, 8.0
HAND0 = (0.12, 1.35, -0.42)       # the earlier motions' right hand (VRChat's camera in it)
EYE_Y = 1.6
LEFT_OFF = (-0.20, -0.60, -0.10)   # the free hand, hanging, in the body's frame
PANEL_UP = 0.05                    # the panel's middle above the grip
SLOW = ['wrist-roll-slow', 'wrist-flicks-slow', 'head-orbit-slow', 'both-slow', 'stick-turn-slow', 'snap-turn-slow', 'sideways-slow']
NAMES = ['walk-half', 'walk-full', 'body-half', 'body-full', 'stick-full', 'stick-turn', 'sideways']


def qmul(a, b):
    w1, x1, y1, z1 = a
    w2, x2, y2, z2 = b
    return [w1 * w2 - x1 * x2 - y1 * y2 - z1 * z2, w1 * x2 + x1 * w2 + y1 * z2 - z1 * y2,
            w1 * y2 - x1 * z2 + y1 * w2 + z1 * x2, w1 * z2 + x1 * y2 - y1 * x2 + z1 * w2]


def yaw_q(psi):
    return [math.cos(psi / 2), 0.0, math.sin(psi / 2), 0.0]


def pitch_q(theta):
    return [math.cos(theta / 2), math.sin(theta / 2), 0.0, 0.0]


def rot_y(v, psi):
    """v turned by yaw psi about +y (the same turn as yaw_q(psi))."""
    x, y, z = v
    c, s = math.cos(psi), math.sin(psi)
    return (c * x + s * z, y, -s * x + c * z)


def look_at(eye, target):
    """[w, x, y, z] of a head at `eye` looking at `target` (identity looks down -z), no roll."""
    dx, dy, dz = (t - e for t, e in zip(target, eye))
    psi = math.atan2(-dx, -dz)
    theta = math.atan2(dy, math.hypot(dx, dz))
    return qmul(yaw_q(psi), pitch_q(theta)), psi


def ease(u):
    """0..1 over the slot with 0.75 s ramps at each end (a walk starts and stops), constant speed between."""
    r = 0.75 / SLOT_S
    if u <= 0:
        return 0.0
    if u >= 1:
        return 1.0
    # Trapezoid speed profile, integrated: area 1 - r.
    if u < r:
        s = u * u / (2 * r)
    elif u > 1 - r:
        s = (1 - r) - (1 - u) ** 2 / (2 * r)
    else:
        s = u - r / 2
    return s / (1 - r)


def frame(t, head, hq, right, rq, left, stick=0.0):
    r = lambda v: [round(float(x), 6) for x in v]
    return {'t': round(t, 4), 'head': {'position': r(head), 'rotation': r(hq)}, 'right': {'position': r(right), 'rotation': r(rq)},
            'left': {'position': r(left), 'rotation': r(yaw_q(0))}, 'stick_x': stick}


def walk(sweep):
    """The hand still; the head on a circle around it (starting where the earlier motions' head is), looking at the panel."""
    cx, cz = HAND0[0], HAND0[2]
    r = math.hypot(0 - cx, 0 - cz)
    phi0 = math.atan2(0 - cx, 0 - cz)
    out = []
    for i in range(int(SLOT_S / STEP) + 1):
        t = i * STEP
        phi = phi0 + sweep * ease(t / SLOT_S)
        head = (cx + r * math.sin(phi), EYE_Y, cz + r * math.cos(phi))
        panel = (HAND0[0], HAND0[1] + PANEL_UP, HAND0[2])
        hq, psi = look_at(head, panel)
        left = tuple(h + o for h, o in zip(head, rot_y(LEFT_OFF, psi)))
        out.append(frame(t, head, hq, HAND0, yaw_q(psi), left))
    return out


def body(sweep, radius=1.2):
    """Walking a circle around a point `radius` ahead, the hand in front turning with the body, the head on the panel."""
    centre = (0.0, -radius)
    grip = (HAND0[0], HAND0[1] - EYE_Y, HAND0[2])   # the hand in the body's frame (body at the head, facing -z)
    out = []
    for i in range(int(SLOT_S / STEP) + 1):
        t = i * STEP
        phi = sweep * ease(t / SLOT_S)              # the body faces the centre: its yaw is the angle walked
        head = (centre[0] + radius * math.sin(phi), EYE_Y, centre[1] + radius * math.cos(phi))
        off = rot_y(grip, phi)
        hand = (head[0] + off[0], head[1] + off[1], head[2] + off[2])
        hq, psi = look_at(head, (hand[0], hand[1] + PANEL_UP, hand[2]))
        left = tuple(h + o for h, o in zip(head, rot_y(LEFT_OFF, phi)))
        # The panel's face to the head, as in walk(): the hand turned only with the body (launch 4) showed VRChat's panel 16 deg
        # turned, larger and lower-left, its left fiducials out of the film, so body-half and body-full scored nothing.
        out.append(frame(t, head, hq, hand, yaw_q(psi), left))
    return out


def stick_full(push_s=1.8, start_s=1.0):
    head = (0.0, EYE_Y, 0.0)
    out = []
    for i in range(int(SLOT_S / STEP) + 1):
        t = i * STEP
        hand = (HAND0[0] + 0.08 * math.sin(2 * math.pi * 0.6 * t), HAND0[1] + 0.05 * math.sin(2 * math.pi * 0.9 * t), HAND0[2])
        hq, _ = look_at(head, (HAND0[0], HAND0[1] + PANEL_UP, HAND0[2]))
        left = tuple(h + o for h, o in zip(head, LEFT_OFF))
        stick = 1.0 if start_s <= t < start_s + push_s else 0.0
        out.append(frame(t, head, hq, hand, yaw_q(0), left, stick))
    return out


def build(src, out):
    out.mkdir(parents=True, exist_ok=True)
    made = {'walk-half': walk(math.pi), 'walk-full': walk(2 * math.pi), 'body-half': body(math.pi), 'body-full': body(2 * math.pi),
            'stick-full': stick_full()}
    alias = {}
    for slot, name in zip(SLOW, NAMES):
        fast = slot.replace('-slow', '-fast')
        if name in made:
            d = {'motion': name, 'fast': False, 'step_s': STEP, 'note': make_note(name), 'frames': made[name]}
            text = json.dumps(d)
        else:
            text = (Path(src) / f'{"stick-turn-slow" if name == "stick-turn" else "sideways-slow"}.json').read_text(encoding='utf-8')
        (out / f'{slot}.json').write_text(text, encoding='utf-8')
        (out / f'{fast}.json').write_text(text, encoding='utf-8')
        alias[slot], alias[fast] = name, f'{name}-b'
    (out / 'alias.json').write_text(json.dumps(alias, indent=1), encoding='utf-8')
    return made


def make_note(name):
    return f'{name}: make_around.py (2026-12-21), the owner\'s "turning around it"; sandbox poses carry no velocity'


def check(made):
    """Speeds and distances as written in the docstring; the panel stays in front of the head in every frame."""
    ok = True
    for name, fr in made.items():
        hp = [f['head']['position'] for f in fr]
        walked = sum(math.dist(a, b) for a, b in zip(hp, hp[1:]))
        peak = max(math.dist(a, b) / STEP for a, b in zip(hp, hp[1:]))
        reach = [math.dist(f['head']['position'], f['right']['position']) for f in fr]
        # The panel in front: the head's forward (-z turned by its rotation) points within 45 deg of the hand.
        worst = 0.0
        for f in fr:
            w, x, y, z = f['head']['rotation']
            fwd = (-(2 * (x * z + w * y)), -(2 * (y * z - w * x)), -(1 - 2 * (x * x + y * y)))
            d = [a - b for a, b in zip(f['right']['position'], f['head']['position'])]
            n = math.sqrt(sum(v * v for v in d))
            worst = max(worst, math.degrees(math.acos(max(-1, min(1, sum(a * b for a, b in zip(fwd, d)) / n)))))
        print(f'{name:>11}: walked {walked:4.2f} m, peak {peak:4.2f} m/s, hand {min(reach):.2f}-{max(reach):.2f} m from the head, '
              f'panel within {worst:4.1f} deg of the view, frames {len(fr)}')
        ok &= len(fr) == int(SLOT_S / STEP) + 1 and worst < 45
    exp = {'walk-full': (2.6, 2.9), 'body-full': (7.3, 7.7), 'walk-half': (1.3, 1.45), 'body-half': (3.6, 3.9), 'stick-full': (0, 0.01)}
    for name, (lo, hi) in exp.items():
        hp = [f['head']['position'] for f in made[name]]
        w = sum(math.dist(a, b) for a, b in zip(hp, hp[1:]))
        ok &= lo <= w <= hi
    sf = made['stick-full']
    ok &= abs(sum(STEP for f in sf if f['stick_x'] == 1.0) - 1.8) < 0.06
    # Full circles end where they started.
    for name in ('walk-full', 'body-full'):
        ok &= math.dist(made[name][0]['head']['position'], made[name][-1]['head']['position']) < 1e-3
    for name in ('body-half', 'body-full'):
        a, b = made[name][0], made['walk-full'][0]
        ok &= all(math.dist(a[d]['position'], b[d]['position']) < 1e-6 and math.dist(a[d]['rotation'], b[d]['rotation']) < 1e-6 for d in ('head', 'right'))
        # The head-to-panel framing stays what it was at the start (the body and hand turn together, the view on the panel).
        rel = []
        for f in made[name]:
            w, x, y, z = f['head']['rotation']
            hw, hx, hy, hz = f['right']['rotation']
            rel.append(round(2 * math.degrees(math.atan2(hy, hw) - math.atan2(y, w)) % 360, 3))
        ok &= max(rel) - min(rel) < 0.5 or (max(rel) > 359 and min(rel) < 1)
    print('make_around check', 'PASSED' if ok else 'FAILED')
    return ok


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--from', dest='src', required=True)
    ap.add_argument('--out', required=True)
    a = ap.parse_args()
    return 0 if check(build(a.src, Path(a.out))) else 1


if __name__ == '__main__':
    raise SystemExit(main())
