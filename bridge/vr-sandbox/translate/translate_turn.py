"""The translation sandbox turn of batch 1227 F (`b1227/translate-turns`): the board in After The Rain translated, then each
motion played with mirror frames before, during and after it, once with the new movement model and once with the model as it
was before batch 1227 (`translate-model.txt` saying `before` in the app's logs folder, read at the app's start).

    python translate_turn.py dry --out <folder>                       (no VR: the plan, the written timing, the frame times)
    python translate_turn.py translate --exe <exe> --logs <logs> --model new|before      (inside a granted turn only)
    python translate_turn.py motions --logs <logs> --out <turn folder> --label new|before  (inside a granted turn only)

Taken from B's held_turn.py (camera-held round 5): poses sent duration 0 at 60 Hz from one thread on the motion's own clock
(a pose per keyframe with a duration blocked the controller and slowed motions to a third); the head swayed 1 mm at 0.7 Hz
throughout (the emulated headset reads "taken off" after ~20 s of a still head and the app pauses); mirror frames by the
sandbox's own probe.exe in a thread (no stall); the menu gate is the app's own reading. Turned on by the stand-in's settings
(translate enabled, French, this computer), never the owner's.

Every figure is the sandbox's: the emulated headset, poses eased by no one (sent directly), no controller velocity, VRChat at the
sandbox's own frame rate. Nothing here says how a headset chain (Virtual Desktop, Steam Link, Air Link) shows it.
"""
import argparse
import json
import math
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / 'camera-held'))
sys.path.insert(0, str(HERE.parent / 'sandbox-preflight'))
import held_turn as ht  # noqa: E402

OWNER = 'b1227/translate-turns'
RATE_HZ = 60.0
READ_YAW = -7.5          # board_view's reading yaw: the words box centred in both eyes
# VRChat's smooth turn (memory "VRChat turn ramp"): nothing to a 0.5 push, ~40 deg/s at 0.6, ~200 deg/s full. Slow = 0.63
# (~60 deg/s), fast = 1.0.
SLOW, FAST = 0.63, 1.0


def yaw_q(deg):
    return [math.cos(math.radians(deg) / 2), 0.0, math.sin(math.radians(deg) / 2), 0.0]


def head_at(yaw_deg, offset=(0.0, 0.0, 0.0)):
    import preflight as p
    return [p.HEAD[0] + offset[0], p.HEAD[1] + offset[1], p.HEAD[2] + offset[2]], yaw_q(yaw_deg)


def motions():
    """Each motion: segments (seconds, right stick x, left stick (x, y), head path or None) and the frames to keep (name, time).
    A head path is f(u in 0..1) -> (position offset, yaw). Every turn goes there and back, so the board is in view at its end."""
    still = None
    out = []

    def turn(name, push, each_s):
        segs = [(0.6, 0.0, (0, 0), still), (each_s, push, (0, 0), still), (0.8, 0.0, (0, 0), still), (each_s, -push, (0, 0), still), (1.2, 0.0, (0, 0), still)]
        t1 = 0.6 + each_s
        frames = [('before', 0.3), ('early', 0.6 + min(0.35, each_s * 0.3)), ('mid', t1 + 0.4), ('back-early', t1 + 0.8 + min(0.35, each_s * 0.3)), ('after', t1 + 0.8 + each_s + 1.0)]
        out.append({'name': name, 'segments': segs, 'frames': frames})

    # 90 deg: ~1.5 s at ~60 deg/s, ~0.45 s at ~200 deg/s; 180 deg twice those.
    turn('turn90-slow', SLOW, 1.5)
    turn('turn90-fast', FAST, 0.45)
    turn('turn180-slow', SLOW, 3.0)
    turn('turn180-fast', FAST, 0.9)
    # Snap turns: three right then three left (smooth-turn VRChat turns a little at each pulse instead; the log says which).
    segs = [(0.6, 0.0, (0, 0), still)]
    for v in (0.95, 0.95, 0.95, -0.95, -0.95, -0.95):
        segs += [(0.15, v, (0, 0), still), (0.6, 0.0, (0, 0), still)]
    segs.append((0.8, 0.0, (0, 0), still))
    out.append({'name': 'snap', 'segments': segs, 'frames': [('before', 0.3), ('mid', 0.6 + 3 * 0.75 - 0.3), ('after', sum(s[0] for s in segs) - 0.2)]})
    # The head round the board (room-scale): an arc of +-25 deg about a point `d` m ahead at the reading yaw, facing it.
    for d in (1.0, 3.0):
        def path(u, d=d):
            a = math.radians(25.0) * math.sin(2 * math.pi * u)   # out to one side, through the middle, to the other, back
            yaw = math.radians(READ_YAW)
            # the point d m ahead (-Z turned by yaw), the head on a circle round it
            cx, cz = -d * math.sin(yaw), -d * math.cos(yaw)
            hx, hz = cx + d * math.sin(yaw + a), cz + d * math.cos(yaw + a)
            return (hx, 0.0, hz), READ_YAW + math.degrees(a)
        out.append({'name': f'orbit-{d:g}m', 'segments': [(0.6, 0.0, (0, 0), still), (6.0, 0.0, (0, 0), path), (0.8, 0.0, (0, 0), still)],
                    'frames': [('before', 0.3), ('side', 0.6 + 1.5), ('middle', 0.6 + 3.0), ('other-side', 0.6 + 4.5), ('after', 7.2)]})
    # Walking past: the left stick sideways and back.
    out.append({'name': 'walk-past', 'segments': [(0.6, 0.0, (0, 0), still), (1.5, 0.0, (0.7, 0.0), still), (0.6, 0.0, (0, 0), still), (1.5, 0.0, (-0.7, 0.0), still), (1.0, 0.0, (0, 0), still)],
                'frames': [('before', 0.3), ('mid', 0.6 + 1.0), ('end-of-leg', 2.4), ('back-mid', 2.7 + 1.0), ('after', 5.0)]})
    return out


def at(m, t):
    """(right stick x, left stick, head offset, yaw) at `t` in motion `m`."""
    s0 = 0.0
    for dur, push, left, path in m['segments']:
        if t < s0 + dur or (dur, push, left, path) == m['segments'][-1]:
            if path:
                (dx, dy, dz), yaw = path(min(1.0, max(0.0, (t - s0) / dur)))
                return push, left, (dx, dy, dz), yaw
            return push, left, (0.0, 0.0, 0.0), READ_YAW
        s0 += dur
    return 0.0, (0, 0), (0.0, 0.0, 0.0), READ_YAW


def length(m):
    return sum(s[0] for s in m['segments'])


def play(call, m, shoot, clock=time.perf_counter, sleep=time.sleep):
    """Plays `m` on its own clock: head (swayed) every tick, the sticks when they change; `shoot(name)` in a thread at each frame's
    time. Returns counts."""
    period = 1.0 / RATE_HZ
    start = clock()
    total = length(m)
    sent, stick, left = 0, None, None
    pending = sorted(m['frames'], key=lambda f: f[1])
    threads = []
    while True:
        t = clock() - start
        t = min(t, total)
        push, lft, off, yaw = at(m, t)
        pos, q = head_at(yaw, off)
        call(action='pose', device='head', position=ht.jittered(pos, t), rotation=q, duration_s=0)
        if push != stick:
            call(action='input', device='right', input='stick_x', value=push, duration_s=0)
            stick = push
        if lft != left:
            call(action='input', device='left', input='stick_x', value=lft[0], duration_s=0)
            call(action='input', device='left', input='stick_y', value=lft[1], duration_s=0)
            left = lft
        sent += 1
        while pending and t >= pending[0][1]:
            name = pending.pop(0)[0]
            th = threading.Thread(target=shoot, args=(name,), daemon=True)
            th.start()
            threads.append(th)
        if t >= total:
            break
        ht.wait_until(start + (math.floor(t / period) + 1) * period, clock, sleep)
    call(action='input', device='right', input='stick_x', value=0.0, duration_s=0)
    call(action='input', device='left', input='stick_x', value=0.0, duration_s=0)
    call(action='input', device='left', input='stick_y', value=0.0, duration_s=0)
    for th in threads:
        th.join(timeout=25)
    return {'sent': sent, 'rate_hz': round(sent / total, 1), 'ended_s': round(clock() - start, 3), 'written_s': round(total, 3), 'start_pc': start}


class Awake:
    """The head swayed 1 mm between motions, so the emulated headset is never read as taken off."""

    def __init__(self, call):
        self.call, self.stop = call, threading.Event()
        self.th = threading.Thread(target=self.run, daemon=True)

    def run(self):
        t0 = time.perf_counter()
        while not self.stop.is_set():
            pos, q = head_at(READ_YAW)
            self.call(action='pose', device='head', position=ht.jittered(pos, time.perf_counter() - t0), rotation=q, duration_s=0)
            time.sleep(0.1)

    def __enter__(self):
        self.th.start()
        return self

    def __exit__(self, *_):
        self.stop.set()
        self.th.join(timeout=2)


def translate_log(logs):
    f = Path(logs) / 'translate.log'
    return f.read_text(encoding='utf-8', errors='replace').splitlines() if f.is_file() else []


def dry(a):
    ok = True
    ms = motions()
    total = 0.0
    for m in ms:
        L = length(m)
        total += L
        times = [t for _, t in m['frames']]
        good = all(0 <= t <= L for t in times)
        ok &= good
        print(f"  {m['name']:13} {L:5.2f} s, frames {', '.join(f'{n}@{t:.2f}' for n, t in m['frames'])} {'ok' if good else 'FRAME OUT OF THE MOTION'}")
    print(f'one model: {len(ms)} motions, {total:.0f} s of motion (+ ~3 s a motion for frames to finish): ~{(total + 3 * len(ms)) / 60:.1f} min')
    # Written timing on a virtual clock with a controller 2/4/8 ms a call (three calls a tick at most).
    for latency in (0.002, 0.004, 0.008):
        for m in ms:
            clock = [0.0]
            shots = []
            def call(**_):
                clock[0] += latency
            r = play(call, m, lambda n: shots.append(n), clock=lambda: clock[0], sleep=lambda d: clock.__setitem__(0, clock[0] + max(d, 1e-4)))
            if abs(r['ended_s'] - r['written_s']) > 8 * latency + 0.03 or len(shots) != len(m['frames']):
                ok = False
                print(f"  {m['name']}: {r}, {len(shots)} frames")
        print(f'virtual clock, {latency * 1000:.0f} ms a call: every motion on its written time, every frame asked')
    # The path: the orbit's head stays on its circle and faces the point.
    m = [x for x in ms if x['name'] == 'orbit-1m'][0]
    for t in (0.6, 2.1, 3.6, 5.1, 6.6):
        _, _, off, yaw = at(m, t)
        print(f'  orbit-1m at {t:.1f} s: head offset {tuple(round(v, 3) for v in off)} m, yaw {yaw:+.1f} deg')
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    (out / 'plan.json').write_text(json.dumps([{'name': m['name'], 'seconds': length(m), 'frames': m['frames']} for m in ms], indent=1), encoding='utf-8')
    print('dry check', 'PASSED' if ok else 'FAILED')
    return 0 if ok else 1


def translate(a):
    """The stand-in's settings to translate the board (French, this computer), the model chosen, the app restarted; waits for a
    translation first shown (translate.log `first shown at`)."""
    import standin_paths
    logs = Path(a.logs)
    call = ht.Fast(OWNER)
    model = logs / 'translate-model.txt'
    if a.model == 'before':
        model.write_text('before', encoding='utf-8')
    else:
        model.unlink(missing_ok=True)
    with Awake(call):
        call(action='app_stop')
        time.sleep(1.0)
        sf = standin_paths.settings_file(OWNER)
        d = json.loads(sf.read_text('utf-8')) if sf.is_file() else {}
        d.setdefault('translate', {}).update({'enabled': True, 'camera': False, 'target': 'fr', 'provider': 'this_computer', 'keep_english': False})
        sf.write_text(json.dumps(d, indent=2, ensure_ascii=False), 'utf-8')
        n = len(translate_log(logs))
        call(action='app', app_exe=a.exe, logs=str(logs))
        end = time.time() + a.wait_s
        while time.time() < end:
            new = translate_log(logs)[n:]
            shown = [l for l in new if 'first shown at' in l]
            model_line = [l for l in new if 'model before batch 1227' in l]
            if shown and len(shown) >= a.lines:
                print(f'translated ({a.model}): {len(shown)} first-shown lines; model line: {bool(model_line)}')
                print('\n'.join(l[:200] for l in shown[:6]))
                return 0
            time.sleep(1.0)
    print(f'NOT translated within {a.wait_s} s ({a.model}); last lines:')
    print('\n'.join(l[:200] for l in translate_log(logs)[-12:]))
    return 1


def qpc_minus_perf():
    """QueryPerformanceCounter seconds (film-probe's clock) minus time.perf_counter(), read together."""
    import ctypes
    k32 = ctypes.windll.kernel32
    c, f = ctypes.c_int64(), ctypes.c_int64()
    k32.QueryPerformanceFrequency(ctypes.byref(f))
    best = None
    for _ in range(5):
        a = time.perf_counter()
        k32.QueryPerformanceCounter(ctypes.byref(c))
        b = time.perf_counter()
        d = c.value / f.value - 0.5 * (a + b)
        if best is None or b - a < best[0]:
            best = (b - a, d)
    return best[1]


FILM_HZ = 12.0


def film_motion(call, m, film_dir, label):
    """Plays `m` while film-probe.exe films the mirror (left eye, quarter size, ~12 frames a second), each frame dated on the
    QPC clock; the motion's start on the same clock. Returns (play result, [(seconds into the motion, jpg path)])."""
    import subprocess
    import preflight
    film_dir.mkdir(parents=True, exist_ok=True)
    prefix = film_dir / f"{label}-{m['name']}"
    L = length(m)
    frames = max(3, min(240, int(L * FILM_HZ) + 2))
    # The stand-in account's environment (openvr's private paths): never the owner's home (preflight.child_env refuses it).
    pr = subprocess.Popen([str(preflight.FILM_PROBE), str(prefix), str(frames), f'{L + 0.1:.2f}', '4', 'left', '85'],
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0),
                          env=preflight.child_env(OWNER))
    ready = pr.stdout.readline()
    if 'ready' not in ready:
        pr.kill()
        raise RuntimeError(f'film-probe not ready: {ready!r} {pr.stderr.read()[:200]!r}')
    offset = qpc_minus_perf()
    r = play(call, m, lambda _n: None)
    try:
        out, err = pr.communicate(timeout=60)
    except Exception:
        pr.kill()
        raise
    start_qpc = r['start_pc'] + offset
    shots = []
    for line in (Path(f'{prefix}-motion.jsonl')).read_text(encoding='utf-8').splitlines():
        d = json.loads(line)
        if d.get('eye') == 0:
            shots.append((d['before_qpc'] - start_qpc, Path(d['path'])))
    r['film'] = out.strip().splitlines()[-1] if out.strip() else err[:200]
    return r, shots


def run_motions(a):
    logs, out = Path(a.logs), Path(a.out)
    shots = out / 'shots'
    call = ht.Fast(OWNER)
    report = []
    only = set(a.only.split(',')) if a.only else None
    ordered = motions()
    # Walking past first, right after the app's start (its anchor dropped where the player stands): the walk starts where the
    # anchor was placed, for both models.
    ordered.sort(key=lambda m: m['name'] != 'walk-past')
    # The app's recording of how translations follow the world (120 s): each turn's head, sticks, OSC, mapping and display.
    (logs / 'translation-record.on').write_text('start', encoding='utf-8')
    for m in ordered:
        if only and m['name'] not in only:
            continue
        menu = ht.app_menu(ht.log_lines(logs))
        if menu != 'closed':
            print(f"{m['name']}: the app reads {menu}: skipped")
            report.append({'name': m['name'], 'skipped': menu})
            continue
        taken = []
        n = len(translate_log(logs))
        r, film = film_motion(call, m, out / 'film', a.label)
        # The frames at the motion's own keyframe times (the film's frame nearest each, on the QPC clock).
        import shutil
        shots.mkdir(parents=True, exist_ok=True)
        for name, at_s in m['frames']:
            if not film:
                break
            t, src = min(film, key=lambda f: abs(f[0] - at_s))
            dst = shots / f"{a.label}-{m['name']}-{name}.jpg"
            if src.is_file():
                shutil.copyfile(src, dst)
            taken.append((name, dst.name, round(t, 3), round(t - at_s, 3)))
        lines = translate_log(logs)[n:]
        r.update({'name': m['name'], 'frames': taken, 'log': [l[:220] for l in lines if 'world follow' in l or 'late' in l or 'corrected' in l][:12]})
        report.append(r)
        print(json.dumps({k: v for k, v in r.items() if k != 'log'}), flush=True)
        with Awake(call):
            time.sleep(a.gap_s)
    (out / f'motions-{a.label}.json').write_text(json.dumps(report, indent=2, default=str), encoding='utf-8')
    return 0


def sheets(a):
    """One picture a motion: its keyframes in rows, the new model left and the model before right, each labelled."""
    import cv2
    import numpy as np
    out = Path(a.out)
    shots, dest = out / 'shots', out / 'sheets'
    dest.mkdir(parents=True, exist_ok=True)
    W = 700
    for m in motions():
        rows = []
        for name, _ in m['frames']:
            cells = []
            for label in ('new', 'before'):
                im = cv2.imread(str(shots / f"{label}-{m['name']}-{name}.jpg"))
                if im is None:
                    im = np.zeros((W, W, 3), np.uint8)
                h = int(im.shape[0] * W / im.shape[1])
                im = cv2.resize(im, (W, h))
                im = im[int(0.25 * h):int(0.70 * h)]
                cv2.putText(im, f'{label} {name}', (8, 26), cv2.FONT_HERSHEY_SIMPLEX, 0.8, (0, 255, 255), 2)
                cells.append(im)
            hh = min(c.shape[0] for c in cells)
            rows.append(np.hstack([cells[0][:hh], np.full((hh, 6, 3), 255, np.uint8), cells[1][:hh]]))
        cv2.imwrite(str(dest / f"{m['name']}.jpg"), np.vstack(rows), [cv2.IMWRITE_JPEG_QUALITY, 88])
        print(dest / f"{m['name']}.jpg")
    return 0


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ask.add_subparsers(dest='cmd', required=True)
    d = sub.add_parser('dry')
    d.add_argument('--out', required=True)
    t = sub.add_parser('translate')
    t.add_argument('--exe', required=True)
    t.add_argument('--logs', required=True)
    t.add_argument('--model', choices=('new', 'before'), required=True)
    t.add_argument('--wait-s', type=float, default=90)
    t.add_argument('--lines', type=int, default=2)
    m = sub.add_parser('motions')
    m.add_argument('--logs', required=True)
    m.add_argument('--out', required=True)
    m.add_argument('--label', choices=('new', 'before'), required=True)
    m.add_argument('--only', help='comma-separated motion names')
    m.add_argument('--gap-s', type=float, default=2.0)
    sh = sub.add_parser('sheets')
    sh.add_argument('--out', required=True)
    a = ask.parse_args()
    return {'dry': dry, 'translate': translate, 'motions': run_motions, 'sheets': sheets}[a.cmd](a)


if __name__ == '__main__':
    sys.exit(main())
