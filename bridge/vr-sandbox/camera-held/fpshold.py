"""Holds the sandbox VRChat near a chosen frame rate with a GPU load beside it (the owner's VRChat runs GPU-bound at 17-38 fps).

The load is gpu-lab's (harness/gpu-load, `load --work-file`: a fragment shader paced at 90 Hz, its work per frame read once a
second). The rate is VRChat's own: SteamVR's compositor frame timing of the scene application (activity.py), new frames a
second over the last 2 s. Every second the work follows the rate multiplicatively toward the target in --target-file (0 or
absent: the load idles at 1 iteration). One json line a second in --log: time, target, rate, work, VRChat's GPU ms.

    python fpshold.py run --target-file T --log L [--stop-file S] [--seconds N]
    python fpshold.py self-test
"""
import argparse
import json
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
LAB = HERE.parent / 'gpu-load' / 'bin' / 'gpu-lab.exe'
if not LAB.exists() and os.environ.get('HARNESS_DATA'):       # a checkout holds only its source; the build lies beside the harness's data
    LAB = Path(os.environ['HARNESS_DATA']).parent / 'gpu-load' / 'bin' / 'gpu-lab.exe'
PACED_HZ = 90
START_WORK = {20: 1200, 35: 700}   # 5.5 us an iteration on this GPU (2026-12-21), started low: the rate falls steeply near a full GPU
MAX_WORK, MIN_WORK = 2000, 1     # 2000 at 90 Hz = 11 ms of each 11.1 ms: the whole GPU
GAIN, STEP = 0.4, 0.15           # work *= (rate / target) ** GAIN, at most 15 % a second (the rate lags 1-2 s)


def next_work(work, rate, target, gain=None, step=None):
    """The work for the next second: toward `target` frames a second from `rate`; off (target 0) idles the load."""
    if not target:
        return MIN_WORK
    if rate is None:
        return work
    if work <= MIN_WORK:
        work = START_WORK.get(min(START_WORK, key=lambda k: abs(k - target)))
    gain = GAIN if gain is None else gain
    step = STEP if step is None else step
    f = (rate / target) ** gain
    f = max(1 - step, min(1 + step, f))
    return int(max(MIN_WORK, min(MAX_WORK, round(work * f))))


def read_target(p):
    try:
        return float(Path(p).read_text(encoding='utf-8').strip() or 0)
    except (OSError, ValueError):
        return 0.0


def run(a):
    import activity as av
    work_file = Path(a.log).with_suffix('.work')
    work = a.start_work or MIN_WORK
    work_file.write_text(str(work), encoding='utf-8')
    lab = subprocess.Popen([str(LAB), 'load', '4080', str(a.seconds), '--work', str(work), '--work-file', str(work_file),
                            '--paced', str(a.paced_hz)], stdout=open(Path(a.log).with_suffix('.lab.log'), 'w'), stderr=subprocess.STDOUT,
                           creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
    probe = av.Activity().compositor()
    end = time.time() + a.seconds
    try:
        with open(a.log, 'a', encoding='utf-8') as log:
            # 2026-12-21 launch 4: VRChat's rate falls from 57 to 0 fps between work 300 and 680 and answers 3-5 s late; a 1 s
            # loop with 15 % steps hunted between 0 and 60 fps. Now: the rate over --period-s, small steps, every --period-s.
            while time.time() < end and lab.poll() is None and not (a.stop_file and Path(a.stop_file).exists()):
                time.sleep(a.period_s)
                tm = sorted(probe.timings(), key=lambda t: t[1])
                rate = av.new_frame_rate(tm, tm[-1][0], window_s=min(a.period_s, 2.2)) if tm else None
                gpu = [t[3] for t in tm[-60:] if t[3] > 0]
                target = read_target(a.target_file)
                work = next_work(work, rate, target, a.gain, a.step)
                work_file.write_text(str(work), encoding='utf-8')
                log.write(json.dumps({'t': round(time.time(), 3), 'target': target, 'rate': None if rate is None else round(rate, 2),
                                      'work': work, 'vrchat_gpu_ms': round(statistics.median(gpu), 2) if gpu else None}) + '\n')
                log.flush()
    finally:
        probe.close()
        lab.terminate()
    return 0


def settled(log, target, since, tol=0.12, need=4):
    """True once the last `need` readings since `since` are within `tol` of `target`."""
    rows = []
    try:
        for l in Path(log).read_text(encoding='utf-8').splitlines():
            r = json.loads(l)
            if r['t'] >= since and r['target'] == target:
                rows.append(r)
    except (OSError, ValueError):
        return False
    last = rows[-need:]
    return len(last) == need and all(r['rate'] and abs(r['rate'] - target) <= tol * target for r in last)


def rate_between(log, t0, t1):
    """The controller's median VRChat rate between unix t0 and t1 (None without readings)."""
    try:
        v = [r['rate'] for r in map(json.loads, Path(log).read_text(encoding='utf-8').splitlines()) if t0 <= r['t'] <= t1 and r['rate']]
    except (OSError, ValueError):
        return None
    return round(statistics.median(v), 1) if v else None


def probe(_):
    """Dry run (SteamVR only): the compositor's frame timings read through activity.py are plausible: frames in order, one a
    display period apart (72 Hz), and the timing struct's size accepted (a wrong layout or entry returns none or garbage)."""
    import activity as av
    p = av.Activity().compositor()
    try:
        time.sleep(2.0)
        tm = sorted(p.timings(), key=lambda t: t[1])
    finally:
        p.close()
    if len(tm) < 20:
        print(f'fpshold probe FAILED: {len(tm)} frame timings')
        return 1
    idx = [t[1] for t in tm]
    dt = [b[0] - a[0] for a, b in zip(tm, tm[1:])]
    period = statistics.median(dt)
    ok = all(b > a for a, b in zip(idx, idx[1:])) and 1 / 100 < period < 1 / 50 and all(0 <= t[2] < 1000 for t in tm)
    print(f"fpshold probe {'PASSED' if ok else 'FAILED'}: {len(tm)} timings, frames {idx[0]}..{idx[-1]}, period {period * 1000:.2f} ms, "
          f"presents {sorted(set(t[2] for t in tm))[:6]}")
    return 0 if ok else 1


def judge_held(windows, lo=12.0, hi=45.0, cv_max=0.15, compositor_min=65.0):
    """(held or not, why) from 10 s windows {'fps', 'compositor_hz', ...}: VRChat's own rate steady within cv_max and between lo
    and hi, the compositor at its display rate (not starved: what a GPU load beside VRChat did on launch 4)."""
    f = [w['fps'] for w in windows if w.get('fps') is not None]
    c = [w['compositor_hz'] for w in windows if w.get('compositor_hz') is not None]
    if len(f) < 3:
        return False, f'{len(f)} windows read'
    mean = statistics.fmean(f)
    cv = statistics.pstdev(f) / mean if mean else 9.0
    if min(c) < compositor_min:
        return False, f'compositor starved: {min(c):.0f} Hz at worst'
    if cv > cv_max:
        return False, f'VRChat not steady: {mean:.1f} fps, spread {cv * 100:.0f} %'
    if not lo <= mean <= hi:
        return False, f'VRChat at {mean:.1f} fps, outside {lo:g}-{hi:g}'
    return True, f'VRChat at {mean:.1f} fps, spread {cv * 100:.0f} %, compositor {min(c):.0f}-{max(c):.0f} Hz'


def watch(a):
    """VRChat's rate with nothing beside it: --seconds of 10 s windows from SteamVR's compositor timings, read every 2 s (128
    frames cover 1.8 s at 72 Hz). Writes --out (json) and prints the verdict (judge_held)."""
    import activity as av
    p = av.Activity().compositor()
    seen = {}
    end = time.time() + a.seconds
    try:
        while time.time() < end:
            for t in p.timings():
                seen[t[1]] = t
            time.sleep(1.5)
    finally:
        p.close()
    fr = sorted(seen.values(), key=lambda t: t[1])
    windows = []
    t0 = fr[0][0] if fr else 0
    k = 0
    while fr and t0 + 10 * (k + 1) <= fr[-1][0]:
        w = [t for t in fr if t0 + 10 * k <= t[0] < t0 + 10 * (k + 1)]
        k += 1
        if len(w) < 50:
            continue
        span = w[-1][0] - w[0][0]
        gpu = [t[3] for t in w if t[3] > 0]
        # One record per VRChat frame, its presents the vsyncs it was shown on (2026-12-21, after launch 5): VRChat's rate is records a
        # second, the compositor's the presents a second.
        windows.append({'fps': round((len(w) - 1) / span, 1), 'compositor_hz': round(sum(t[2] for t in w[:-1]) / span, 1),
                        'frames_missing': (w[-1][1] - w[0][1] + 1) - len(w), 'vrchat_gpu_ms': round(statistics.median(gpu), 1) if gpu else None})
    held, why = judge_held(windows)
    Path(a.out).write_text(json.dumps({'held': held, 'why': why, 'windows': windows}, indent=1), encoding='utf-8')
    for w in windows:
        print(json.dumps(w))
    print('rate', 'HELD' if held else 'NOT HELD', why, flush=True)
    return 0 if held else 1


def self_test(_):
    ok = True
    # A made-up GPU-bound game: its rate is what the GPU leaves it, 66 fps alone, 10 ms a frame, the load's share taken first.
    def game(work):
        share = min(0.98, work * 5.5e-6 * PACED_HZ)
        return min(66.0, (1 - share) / 0.010)
    for target in (20, 35):
        w, past = MIN_WORK, [MIN_WORK, MIN_WORK]
        trace = []
        for _ in range(40):   # the measured rate is the 2 s window's: two updates late
            w = next_work(w, (game(past[0]) + game(past[1])) / 2, target)
            past = [past[1], w]
            trace.append(round(game(w)))
        ok &= all(abs(x - target) <= 0.12 * target for x in trace[-15:])
        print(f'target {target}: work {w}, game {game(w):.1f} fps, trace {trace}')
    ok &= judge_held([{'fps': 21, 'compositor_hz': 71.8}, {'fps': 20, 'compositor_hz': 72}, {'fps': 22, 'compositor_hz': 72}])[0]
    ok &= not judge_held([{'fps': 21, 'compositor_hz': 45}, {'fps': 20, 'compositor_hz': 72}, {'fps': 22, 'compositor_hz': 72}])[0]
    ok &= not judge_held([{'fps': 5, 'compositor_hz': 72}, {'fps': 50, 'compositor_hz': 72}, {'fps': 22, 'compositor_hz': 72}])[0]
    ok &= next_work(900, 30, 0) == MIN_WORK and next_work(900, None, 20) == 900
    print('fpshold self-test', 'PASSED' if ok else 'FAILED')
    return 0 if ok else 1


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest='cmd', required=True)
    r = sub.add_parser('run')
    r.add_argument('--target-file', required=True)
    r.add_argument('--log', required=True)
    r.add_argument('--stop-file')
    r.add_argument('--seconds', type=int, default=2400)
    r.add_argument('--period-s', type=float, default=3.0)
    r.add_argument('--gain', type=float, default=0.3)
    r.add_argument('--step', type=float, default=0.06)
    r.add_argument('--start-work', type=int, default=0)
    r.add_argument('--paced-hz', type=int, default=PACED_HZ, help='smaller draws more often: the compositor and VRChat get in between')
    sub.add_parser('self-test')
    sub.add_parser('probe')
    w = sub.add_parser('watch')
    w.add_argument('--seconds', type=int, default=60)
    w.add_argument('--out', required=True)
    a = ap.parse_args()
    return {'run': run, 'self-test': self_test, 'probe': probe, 'watch': watch}[a.cmd](a)


if __name__ == '__main__':
    sys.path.insert(0, str(HERE))
    sys.exit(main())
