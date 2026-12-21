"""Holds the sandbox VRChat near a chosen frame rate on the processor, leaving the GPU (and SteamVR's compositor) alone.

VRChat's process is kept to `--cores` logical processors (its affinity, changed live; put back at the end), and one busy
thread per kept processor, pinned to it at above-normal priority, takes a share `duty` of every 10 ms there. VRChat gets the
rest. Every second the duty follows VRChat's rate toward the target in --target-file (0 or absent: duty 0, the affinity put
back). The rate is VRChat's own: SteamVR's compositor records, one per VRChat frame (activity.py), over the last 2 s; or, for
the dry proof, a stand-in's rate file (--rate-file). One json line a second in --log.

    python cpuhold.py run --name VRChat.exe --target-file T --log L [--cores 2] [--seconds N] [--rate-file F]
    python cpuhold.py standin --rate-file F --seconds N [--work-ms 12]   a CPU-bound stand-in renderer (frames of fixed work)
    python cpuhold.py dry --out D                                         the stand-in held at 20 then 35 fps, judged
    python cpuhold.py self-test
"""
import argparse
import ctypes
import json
import multiprocessing as mp
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
SLICE_S = 0.010
MAX_DUTY = 0.95
GAIN, STEP = 0.5, 0.08        # see next_duty
ABOVE_NORMAL = 0x8000


def next_duty(duty, rate, target):
    """The busy share for the next second. VRChat's rate goes about with the share left to it, so that share is scaled by
    (target / rate) ** GAIN: the same loop at every target (0.5 of the way a second; the rate lags 1-2 s), at most STEP a second."""
    if not target:
        return 0.0
    if rate is None or rate <= 0:
        return duty
    free = max(1 - MAX_DUTY, 1 - duty)
    new_free = free * (target / rate) ** GAIN
    new_free = max(free - STEP, min(free + STEP, new_free))
    return max(0.0, min(MAX_DUTY, 1 - new_free))


def read_target(p):
    try:
        return float(Path(p).read_text(encoding='utf-8').strip() or 0)
    except (OSError, ValueError):
        return 0.0


def hog(core, duty_file, stop_file):
    """One busy thread on `core`: spins `duty` of every 10 ms slice, sleeps the rest (1 ms timer)."""
    import psutil
    p = psutil.Process()
    p.cpu_affinity([core])
    try:
        ctypes.windll.kernel32.SetPriorityClass(ctypes.windll.kernel32.GetCurrentProcess(), ABOVE_NORMAL)
        ctypes.windll.winmm.timeBeginPeriod(1)
    except Exception:
        pass
    duty, read_at = 0.0, 0.0
    while not Path(stop_file).exists():
        now = time.perf_counter()
        if now - read_at > 0.2:
            read_at = now
            try:
                duty = float(Path(duty_file).read_text(encoding='utf-8') or 0)
            except (OSError, ValueError):
                pass
        end = now + duty * SLICE_S
        while time.perf_counter() < end:
            pass
        rest = SLICE_S - (time.perf_counter() - now)
        if rest > 0:
            time.sleep(rest)


def find(name):
    import psutil
    for p in psutil.process_iter(['name']):
        if (p.info['name'] or '').lower() == name.lower():
            return p
    return None


def rate_from_file(p):
    try:
        return json.loads(Path(p).read_text(encoding='utf-8'))['fps']
    except (OSError, ValueError, KeyError):
        return None


def run(a):
    import psutil
    log_path = Path(a.log)
    duty_file, stop_file = log_path.with_suffix('.duty'), log_path.with_suffix('.stop')
    duty_file.write_text('0', encoding='utf-8')
    stop_file.unlink(missing_ok=True)
    target_proc = psutil.Process(a.pid) if a.pid else find(a.name)
    if target_proc is None:
        print(f'cpuhold: no {a.name} running', flush=True)
        return 2
    was = target_proc.cpu_affinity()
    # The kept processors: the last ones (away from processor 0, where the system and SteamVR's threads tend to run).
    every = list(range(psutil.cpu_count()))
    cores = every[-a.cores:]
    hogs = [mp.Process(target=hog, args=(c, str(duty_file), str(stop_file)), daemon=True) for c in cores]
    for h in hogs:
        h.start()
    probe = None
    if not a.rate_file:
        import activity as av
        probe = av.Activity().compositor()
    duty, kept = 0.0, False
    end = time.time() + a.seconds
    try:
        with open(log_path, 'a', encoding='utf-8') as log:
            while time.time() < end and not Path(a.stop_file or stop_file).exists():
                target = read_target(a.target_file)
                if target and not kept:
                    target_proc.cpu_affinity(cores)
                    kept = True
                elif not target and kept:
                    target_proc.cpu_affinity(was)
                    kept = False
                if a.rate_file:
                    rate = rate_from_file(a.rate_file)
                else:
                    import activity as av
                    tm = probe.timings()
                    rate = av.new_frame_rate(tm, tm[-1][0]) if tm else None
                duty = next_duty(duty, rate, target)
                duty_file.write_text(f'{duty:.3f}', encoding='utf-8')
                log.write(json.dumps({'t': round(time.time(), 2), 'target': target, 'rate': rate and round(rate, 1), 'duty': round(duty, 3), 'cores': cores if kept else None}) + '\n')
                log.flush()
                time.sleep(1.0)
    finally:
        stop_file.write_text('stop', encoding='utf-8')
        for h in hogs:
            h.join(timeout=3)
        try:
            target_proc.cpu_affinity(was)
        except psutil.Error:
            pass
        if probe:
            probe.close()
        print(f'cpuhold: affinity put back to {len(was)} processors', flush=True)
    return 0


def standin(a):
    """A CPU-bound renderer standing in for VRChat: each frame is `work_ms` of busy work on one thread (at full speed); its frames a
    second over the last 2 s go to --rate-file twice a second."""
    times = []
    end = time.time() + a.seconds
    wrote = 0.0
    # The work per frame as a count, measured once at full speed.
    t0 = time.perf_counter()
    n = 0
    while time.perf_counter() - t0 < 0.2:
        for _ in range(1000):
            pass
        n += 1
    per_ms = n / 200.0
    count = max(1, int(per_ms * a.work_ms))
    while time.time() < end:
        for _ in range(count):
            for _ in range(1000):
                pass
        now = time.perf_counter()
        times.append(now)
        times = [t for t in times if t > now - 2.0]
        if now - wrote > 0.5 and len(times) > 2:
            wrote = now
            Path(a.rate_file).write_text(json.dumps({'fps': (len(times) - 1) / (times[-1] - times[0])}), encoding='utf-8')
    return 0


def dry(a):
    """The stand-in renderer (about 80 fps alone) held at 20 fps for 40 s, then 35 fps for 40 s; the last 30 s of each judged in
    10 s windows like a turn's rate check (steady within 15 %). Proves the live affinity, the busy threads and the loop without
    VRChat; VRChat itself is multi-threaded, so its first minute in a turn finds its own duty (and --cores)."""
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    rate_file, target_file, log = out / 'standin-rate.json', out / 'target.txt', out / 'cpuhold.log'
    log.unlink(missing_ok=True)
    target_file.write_text('0', encoding='utf-8')
    py = sys.executable
    s = subprocess.Popen([py, str(Path(__file__)), 'standin', '--rate-file', str(rate_file), '--seconds', '95', '--work-ms', '12'])
    time.sleep(3)
    alone = rate_from_file(rate_file)
    h = subprocess.Popen([py, str(Path(__file__)), 'run', '--pid', str(s.pid), '--target-file', str(target_file), '--log', str(log),
                          '--cores', '1', '--seconds', '88', '--rate-file', str(rate_file)])
    verdicts = {}
    for target in (20, 35):
        target_file.write_text(str(target), encoding='utf-8')
        t_start = time.time()
        time.sleep(40)
        rows = [json.loads(l) for l in log.read_text(encoding='utf-8').splitlines() if l.strip()]
        w = [r['rate'] for r in rows if r['t'] > t_start + 10 and r['rate']]
        windows = [w[i:i + 10] for i in range(0, len(w) - 9, 10)]
        means = [statistics.fmean(x) for x in windows]
        cv = statistics.pstdev(w) / statistics.fmean(w) if w else 9
        held = bool(means) and all(abs(m - target) <= 0.15 * target for m in means) and cv <= 0.15
        verdicts[target] = {'held': held, 'windows_fps': [round(m, 1) for m in means], 'spread': round(cv, 3),
                            'duty': rows[-1]['duty'] if rows else None}
    target_file.write_text('0', encoding='utf-8')
    h.wait(timeout=30)
    s.wait(timeout=30)
    rep = {'standin_alone_fps': alone and round(alone, 1), 'held': verdicts}
    (out / 'cpuhold-dry.json').write_text(json.dumps(rep, indent=1), encoding='utf-8')
    print(json.dumps(rep), flush=True)
    return 0 if all(v['held'] for v in verdicts.values()) else 1


def self_test(_):
    ok = True
    # A made-up CPU-bound game: 80 fps with the processors to itself, the busy share taken off.
    game = lambda d: 80.0 * (1 - d)
    for target in (20, 35):
        d, past = 0.0, [0.0, 0.0]
        trace = []
        for _ in range(60):
            d = next_duty(d, (game(past[0]) + game(past[1])) / 2, target)
            past = [past[1], d]
            trace.append(round(game(d)))
        ok &= all(abs(x - target) <= 0.12 * target for x in trace[-15:])
        print(f'target {target}: duty {d:.2f}, game {game(d):.1f} fps, last {trace[-10:]}')
    ok &= next_duty(0.5, 30, 0) == 0.0 and next_duty(0.5, None, 20) == 0.5
    print('cpuhold self-test', 'PASSED' if ok else 'FAILED')
    return 0 if ok else 1


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest='cmd', required=True)
    r = sub.add_parser('run')
    r.add_argument('--name', default='VRChat.exe')
    r.add_argument('--pid', type=int)
    r.add_argument('--target-file', required=True)
    r.add_argument('--log', required=True)
    r.add_argument('--cores', type=int, default=2)
    r.add_argument('--seconds', type=float, default=3600)
    r.add_argument('--rate-file')
    r.add_argument('--stop-file')
    s = sub.add_parser('standin')
    s.add_argument('--rate-file', required=True)
    s.add_argument('--seconds', type=float, default=60)
    s.add_argument('--work-ms', type=float, default=12)
    d = sub.add_parser('dry')
    d.add_argument('--out', required=True)
    sub.add_parser('self-test')
    a = ap.parse_args()
    return {'run': run, 'standin': standin, 'dry': dry, 'self-test': self_test}[a.cmd](a)


if __name__ == '__main__':
    sys.exit(main())
