"""A repeatable run in the VR sandbox for the 3D view that stays in VRChat's world (batch 2026-11-30, stream M).

The test program (a development build) records every overlay turn and every value VRChat says over OSC to
`<logs>/world-motion.jsonl` when `<logs>/world-motion.on` exists as it starts (`overlay/world_motion.rs`); this script
names the parts of the run in it (`<logs>/world-motion.jsonl.mark`) and moves the emulated player: still, walking in the
room, walking with the stick (a square, half pushes, strafes, diagonals, the head turned), smooth turns, jumps, still
again. VRChat's camera must be out and left alone (the ground truth: `orbiters_translate::replay`).

    python tools/vr-sandbox/world_motion_run.py --owner b1130/m --logs <dir> [--seed 1130] [--only walk,turn]

Every step is one bounded sandbox request; nothing is sent to VRChat but the emulated controllers' and head's input.
"""
import argparse
import json
import math
import random
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import sandbox  # noqa: E402

HEAD = [0.0, 1.6, 0.0]


def quat_yaw(deg):
    """A quaternion (w, x, y, z) turning `deg` about +Y (positive: to the left)."""
    a = math.radians(deg) / 2
    return [math.cos(a), 0.0, math.sin(a), 0.0]


class Run:
    def __init__(self, owner, logs, seed):
        self.owner = owner
        self.marks = Path(logs) / 'world-motion.jsonl.mark'
        self.rng = random.Random(seed)
        self.log = []

    def call(self, **args):
        answer = sandbox.remote(args, owner=self.owner)
        self.log.append({'t': time.time(), 'args': args})
        return answer

    def mark(self, text):
        # The overlay reads it within 50 ms; wait for it to be taken so that two marks never merge.
        self.marks.write_text(text + '\n')
        for _ in range(40):
            if not self.marks.exists():
                break
            time.sleep(0.025)
        print(json.dumps({'mark': text, 'at': time.time()}), flush=True)

    def head(self, position=None, yaw=0.0, seconds=0.0):
        self.call(action='pose', device='head', position=position or HEAD, rotation=quat_yaw(yaw), duration_s=seconds)

    def stick(self, hand, axis, value, seconds):
        self.call(action='input', device=hand, input='stick_' + axis, value=value, duration_s=seconds)

    def both(self, hand, x, y, seconds):
        # Two axes at once: set both, hold, release both.
        self.call(action='input', device=hand, input='stick_x', value=x)
        self.call(action='input', device=hand, input='stick_y', value=y)
        time.sleep(seconds)
        self.call(action='input', device=hand, input='stick_x', value=0)
        self.call(action='input', device=hand, input='stick_y', value=0)

    def settle(self, seconds=1.2):
        time.sleep(seconds)

    def jitter(self, seconds):
        return round(seconds * self.rng.uniform(0.85, 1.15), 2)

    # The parts. Kinds the truth uses: walk (stick forward, head level), turn (turning stick, head still), room (head walks in
    # the room, sticks at rest). Others are measured only.
    def still(self, n, seconds=6.0):
        self.mark(f'still {n}')
        time.sleep(seconds)

    def room(self):
        self.mark('room forward and back')
        self.head([0.0, 1.6, -1.0], 0, 2.0)
        self.settle(0.8)
        self.head(HEAD, 0, 2.0)
        self.settle(0.8)

    def walk(self, label, seconds, value=1.0):
        self.mark(f'walk {label}')
        self.stick('left', 'y', value, self.jitter(seconds))
        self.settle()

    def turn(self, label, seconds, value=1.0):
        self.mark(f'turn {label}')
        self.stick('right', 'x', value, self.jitter(seconds))
        self.settle()

    def snap(self, label, value=1.0):
        self.mark(f'snap {label}')
        self.stick('right', 'x', value, 0.25)
        self.settle()

    def strafe(self, label, value):
        self.mark(f'strafe {label}')
        self.stick('left', 'x', value, self.jitter(1.5))
        self.settle()

    def diagonal(self):
        self.mark('diagonal forward right')
        self.both('left', 0.7, 0.7, self.jitter(1.5))
        self.settle()

    def walk_looking_aside(self):
        self.mark('aside head turned 40 degrees, stick forward')
        self.head(HEAD, 40, 0.6)
        self.settle(0.4)
        self.stick('left', 'y', 1.0, self.jitter(1.5))
        self.settle()
        self.head(HEAD, 0, 0.6)
        self.settle(0.4)

    def jump(self, n):
        self.mark(f'jump {n}')
        self.call(action='input', device='right', input='a', value=1, duration_s=0.15)
        self.settle(1.6)

    def square(self):
        for side in range(4):
            self.walk(f'square side {side + 1}', 1.5)
            self.turn(f'square corner {side + 1}', 0.9)


def main():
    p = argparse.ArgumentParser()
    p.add_argument('--owner', required=True)
    p.add_argument('--logs', required=True)
    p.add_argument('--seed', type=int, default=1130)
    p.add_argument('--only', default='')
    a = p.parse_args()
    r = Run(a.owner, a.logs, a.seed)
    parts = [
        ('still', lambda: r.still(1)),
        ('room', r.room),
        ('walk', lambda: r.walk('forward full', 2.0)),
        ('walk', lambda: r.walk('forward half', 2.0, 0.5)),
        ('walk', lambda: r.walk('back', 1.5, -1.0)),
        ('turn', lambda: r.turn('right full', 1.0)),
        ('turn', lambda: r.turn('left half', 1.2, -0.5)),
        ('square', r.square),
        ('strafe', lambda: r.strafe('right', 1.0)),
        ('strafe', lambda: r.strafe('left', -1.0)),
        ('diagonal', r.diagonal),
        ('aside', r.walk_looking_aside),
        ('jump', lambda: r.jump(1)),
        ('jump', lambda: r.jump(2)),
        ('still', lambda: r.still(2, 10.0)),
    ]
    only = set(filter(None, a.only.split(',')))
    r.head(HEAD, 0, 0.5)
    r.settle(1.0)
    for kind, part in parts:
        if not only or kind in only:
            part()
    r.mark('end')
    print(json.dumps({'requests': len(r.log)}))


if __name__ == '__main__':
    main()
