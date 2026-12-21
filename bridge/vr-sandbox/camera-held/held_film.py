"""The held-camera film turn of batch 1227 (round 2 of camera-solve, also frame-clock): several test apps in ONE hold, the camera
HELD by the right controller throughout, each app run a fresh recorder (Calibration check) over the guide's 2-minute schedule with
half the motions played (the slow ones or the fast ones, a free slot before each), every played motion filmed by film-probe.exe
(left eye, quarter size, ~12 frames a second, dated on the QPC clock).

    python held_film.py dry  --kf <keyframes>
    python held_film.py turn --kf <keyframes> --owner b1227/camera-solve --out <turn folder> \
        --run main:slow=<exe> --run solve:slow=<exe> --run main:fast=<exe> --run solve:fast=<exe> --run clock:fast=<exe>
    python held_film.py sheets --out <turn folder> --labels main,solve        (offline, after the turn)

Each `--run label:half=exe` is one app start (its logs in <exe folder>/logs): the app stopped, the recorder re-armed in the owner's
stand-in settings, the app started, the right grip kept at 1 and the hold confirmed by N4N0's marks (else one take at the panel), then
the half's 7 motions on the guide's clock. Same starting state for every run: the same keyframes, the hands put at each motion's
first keyframe before its slot, the head kept awake. What the app drew is in its recorder (`p` placement and `d` differential
records, and on the camera-solve build `l` per-look records); the film is the composited eye, frames where the app measured no
panel (no `d` record with 4+ marks within 60 ms) masked grey in the sheets. Reuses held_turn.py's player, take and judgements.
"""
import argparse
import json
import shutil
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE.parent / 'translate'))
import held_turn as ht  # noqa: E402
import calswitch  # noqa: E402

FILM_HZ = 12.0
LEAD_S = 6.0           # the film starts this long before its motion's slot
SHEET_AT = (0.1, 0.3, 0.5, 0.7, 0.9)   # frames on a sheet, as shares of the motion
HALVES = {'slow': list(range(0, 14, 2)), 'fast': list(range(1, 14, 2))}


def parse_run(s):
    head, exe = s.split('=', 1)
    label, half = head.split(':')
    if half not in HALVES:
        raise SystemExit(f'{s}: half must be slow or fast')
    return {'label': label, 'half': half, 'exe': Path(exe)}


def film_slot(call, track, at_unix, film_dir, name):
    """Films the mirror from LEAD_S before the slot to its end while the motion plays on the guide's clock. Returns (play result or
    None with why, [(seconds into the motion, jpg)])."""
    import preflight
    from translate_turn import qpc_minus_perf
    film_dir.mkdir(parents=True, exist_ok=True)
    prefix = film_dir / name
    lead = max(1.0, at_unix - time.time())
    dur = lead + track.duration + 0.3
    frames = max(3, min(240, int(dur * FILM_HZ) + 2))
    box = {}

    def go(_pr):
        box['offset'] = qpc_minus_perf()
        box['perf_minus_unix'] = time.perf_counter() - time.time()
        if time.time() > at_unix - 0.3:
            return {'skipped': 'the film was ready after the slot began'}
        return ht.play(call, track, at_unix + box['perf_minus_unix'])

    try:
        pr = preflight.run_probe([str(preflight.FILM_PROBE), str(prefix), str(frames), f'{dur:.2f}', '4', 'left', '85'],
                                 preflight.child_env(ht.OWNER), film_dir / f'probe-{name}', 60, ready=go)
    except RuntimeError as e:
        # No film: the motion still plays on its slot (the recorder scores it), unfilmed.
        if time.time() < at_unix - 0.3:
            return ht.play(call, track, at_unix + time.perf_counter() - time.time()), [], f'no film: {e}'[:200]
        return None, [], f'no film and past the slot: {e}'[:200]
    r = pr.played
    shots = []
    mj = Path(f'{prefix}-motion.jsonl')
    if mj.is_file() and 'offset' in box:
        start_qpc = at_unix + box['perf_minus_unix'] + box['offset']
        for line in mj.read_text(encoding='utf-8').splitlines():
            d = json.loads(line)
            if d.get('eye') == 0:
                shots.append((round(d['before_qpc'] - start_qpc, 3), d['path']))
    summary = [l for l in pr.stdout.strip().splitlines() if l.startswith('{"frames"')][-1:]
    return r, shots, (summary[0] if summary else (pr.stderr or '')[:200])


def run(a):
    ht.OWNER = a.owner
    ht.SWAY_M, ht.SWAY_DEG = ht.SWAY_M * a.sway_scale, ht.SWAY_DEG * a.sway_scale
    out = Path(a.out)
    steps, problems = ht.plan(a.kf)
    if problems:
        raise SystemExit('; '.join(problems))
    runs = [parse_run(s) for s in a.run]
    for r in runs:
        if not r['exe'].is_file():
            raise SystemExit(f"{r['exe']} missing")
    call = ht.Fast(a.owner)
    call.last['right'] = (list(a.right_at), [1, 0, 0, 0])
    began = time.monotonic()
    report = {'owner': a.owner, 'runs': []}

    def say(*x):
        print(f'[{time.monotonic() - began:6.1f}s]', *x, flush=True)

    def save():
        (out / 'held-film.json').write_text(json.dumps(report, indent=2, default=str), encoding='utf-8')

    def wake():
        import preflight as p
        for k in range(4):
            h = list(p.HEAD)
            h[0] += 0.02 * (1 if k % 2 else -1)
            call(action='pose', device='head', position=h, rotation=list(p.pitch_q(-35 + (3 if k % 2 else -3))), duration_s=0)
            time.sleep(0.25)

    def start_app(exe):
        logs = exe.parent / 'logs'
        logs.mkdir(parents=True, exist_ok=True)
        (logs / 'camera-carry.txt').unlink(missing_ok=True)   # every build at its default carry
        (logs / 'hand-carry.txt').unlink(missing_ok=True)
        cal = logs / 'calibration'
        before = set(cal.glob('*.jsonl'))
        call(action='app_stop')
        time.sleep(1.0)
        since = ht.utc(time.time() - 1)
        call(action='app', app_exe=str(exe), logs=str(logs))
        up = time.time()
        # 2026-12-21 launch 2: main's fast run started with VRChat's camera already in the right hand (left there by the run before)
        # and read it as "opened by the left hand"; it never took it after that. Every run now starts as the first did: the app
        # settled, VRChat's camera closed and opened fresh in view, the right grip taking it; only then the recorder.
        while time.time() < up + a.settle_s:
            wake()
        fresh = fresh_camera(logs, since)
        say(f'camera: {fresh}')
        # A start clears the switch (nightly.9 on): it is turned on over the app's own link once its service runs (calswitch.py).
        end = time.time() + 40
        sent = False
        while time.time() < end:
            if not sent:
                ep = calswitch.endpoint_of(exe)
                if ep:
                    calswitch.send(ep[0], ep[1])
                    sent = True
            new = set(cal.glob('*.jsonl')) - before
            if new:
                rec = max(new)
                return logs, rec, int(rec.stem) / 1000.0, since
            wake()
        return logs, None, None, since

    def fresh_camera(logs, since):
        """VRChat's camera closed, then opened by the right hand at preflight's camera pose and taken by the right grip, each step
        read back from the app's log: 'opened and taken', or what was missing."""
        import preflight as p
        for attempt in (1, 2):
            call(action='input', device='right', input='grip', value=0.0, duration_s=0)
            call(action='camera_mode', mode=0)
            time.sleep(1.2)
            call(action='pose', device='head', position=list(p.HEAD), rotation=list(p.pitch_q(-35)), duration_s=0.3)
            call(action='pose', device='left', position=list(p.LEFT), rotation=[1, 0, 0, 0], duration_s=0.3)
            call(action='pose', device='right', position=list(p.CAMERA_RIGHT), rotation=[1, 0, 0, 0], duration_s=0.3)
            time.sleep(0.5)
            mark = ht.utc(time.time() - 0.5)
            call(action='camera', device='right')
            end = time.time() + 6
            opened = False
            while time.time() < end and not opened:
                opened = any('camera reckon: opened' in l for l in ht.log_lines(logs, mark))
                time.sleep(0.3)
            if not opened:
                # preflight's lesson (2026-12-06): the gesture can leave the Quick Menu open instead; one press closes it.
                call(action='menu', device='left', menu='quick')
                time.sleep(2.0)
                continue
            call(action='input', device='right', input='grip', value=1.0, duration_s=0)
            end = time.time() + 5
            while time.time() < end:
                if any('camera reckon: Happened' in l and 'taken: Some(1)' in l for l in ht.log_lines(logs, mark)):
                    return f'opened and taken (try {attempt})'
                time.sleep(0.3)
            return f'opened, the right grip not read as a take (try {attempt})'
        return 'not opened after two tries'

    def ensure_held(logs, since):
        call(action='input', device='right', input='grip', value=1.0, duration_s=0)
        end = time.time() + 10
        while time.time() < end:
            wake()
            ht.nudge(call)
            if ht.held_state(ht.log_lines(logs, since)) == 'held right (marks)':
                return 'held right (marks)'
        say('not seen held by the marks: one take at the panel')
        return ht.take_right(call, logs, say)

    for run_ in runs:
        label, half, exe = run_['label'], run_['half'], run_['exe']
        tag = f'{label}/{half}'
        if time.monotonic() - began > a.budget_s:
            say(f'{tag}: past the budget, not started')
            report['runs'].append({'label': label, 'half': half, 'skipped': 'budget'})
            save()
            continue
        logs, rec, start, since = start_app(exe)
        if not rec:
            say(f'{tag}: no recording started: the turn stops here (every later run would fail the same way)')
            report['runs'].append({'label': label, 'half': half, 'skipped': 'no recording'})
            save()
            break
        say(f'{tag}: recording {rec.name}')
        state = ensure_held(logs, since)
        say(f'{tag}: {state}')
        played = []
        for k in HALVES[half]:
            s = steps[k]
            at = start + s['start']
            track = ht.Track(s['path'])
            # The first slots come soon after the take: the film's lead shrinks to what is left (at least 2.5 s).
            if time.time() > at - 2.5:
                played.append({'k': k, 'name': s['name'], 'skipped': 'no time before its slot'})
                continue
            for dev, (pp, q) in track.at(0.0).items():
                call(action='pose', device=dev, position=pp, rotation=q, duration_s=0)
            app = ht.app_menu(ht.log_lines(logs))
            if app != 'closed':
                say(f'{tag} {s["name"]}: the app reads {app}: one menu press, a new reading')
                call(action='menu', device='left', menu='quick')
                time.sleep(1.5)
                app = ht.app_menu(ht.log_lines(logs))
                if app != 'closed':
                    played.append({'k': k, 'name': s['name'], 'skipped': f'menu {app}'})
                    continue
            held = ht.held_state(ht.log_lines(logs, since))
            # Wait to LEAD_S before the slot (the film's lead), the head kept awake.
            while time.time() < at - LEAD_S:
                wake()
            r, shots, film = film_slot(call, track, at, out / 'film', f'{label}-{s["name"]}')
            item = {'k': k, 'name': s['name'], 'held_before': held, 'play': r, 'film': film, 'frames': shots}
            played.append(item)
            say(f'{tag} {s["name"]}: {r}, {held}, {len(shots)} frames')
        # The recorder ends itself at 2 minutes: the next start waits for it.
        while time.time() < start + ht.RECORDING_S + 1.5:
            wake()
        lines = ht.log_lines(logs, since)
        twin = [l[:400] for l in lines if 'held twin:' in l or 'frame clock' in l][-60:]
        solve = [l[:400] for l in lines if 'camera solve:' in l][-60:]
        report['runs'].append({'label': label, 'half': half, 'exe': str(exe), 'file': rec.name, 'start_unix': start, 'held': state,
                               'played': played, 'held_end': ht.held_state(lines), 'held_twin_lines': twin, 'solve_lines': solve})
        # Keep this run's logs now: the next run of the same exe would append to them.
        keep = out / f'{label}-{half}'
        keep.mkdir(parents=True, exist_ok=True)
        for f in (rec, logs / 'vr-test.log', logs / 'n4n0.log', logs / 'camera-reposition.jsonl'):
            if f.is_file():
                shutil.copyfile(f, keep / f.name)
        save()
    say('done; calls retried', call.retried)
    return 0


def d_times(jsonl, start_unix):
    """Unix times of the recorder's differential looks with 4+ marks (the panel measured in the eye picture)."""
    lines = [json.loads(l) for l in Path(jsonl).read_text(encoding='utf-8').splitlines() if l.strip()]
    if not lines:
        return []
    t0 = lines[0]['t']
    return sorted(start_unix + (r['t'] - t0) / 1e9 for r in lines
                  if r.get('k') == 'd' and (r.get('nm') or 0) >= 4 and any(x is not None for x in (r.get('mr') or [])))


def sheets(a):
    """One picture a motion: rows at SHEET_AT of the motion, one column per label; a frame with no measured panel within 60 ms
    is masked grey ('panel not measured')."""
    import bisect
    import cv2
    import numpy as np
    out = Path(a.out)
    rep = json.loads((out / 'held-film.json').read_text(encoding='utf-8'))
    dest = out / 'sheets'
    dest.mkdir(parents=True, exist_ok=True)
    labels = a.labels.split(',')
    by = {}
    for r in rep['runs']:
        if 'file' not in r:
            continue
        rec = out / f"{r['label']}-{r['half']}" / r['file']
        measured = d_times(rec, r['start_unix']) if rec.is_file() else []
        for p in r['played']:
            if p.get('frames'):
                by[(r['label'], p['name'])] = (p, r['start_unix'] + 8.0 + 8.0 * p['k'], measured)
    W = 520
    names = sorted({n for (_, n) in by}, key=lambda n: ht.SLOTS.index(n))
    for n in names:
        rows = []
        for share in SHEET_AT:
            cells = []
            for label in labels:
                im = np.zeros((W, W, 3), np.uint8)
                text = f'{label} {n} {share:.0%}: no frame'
                if (label, n) in by:
                    p, at, measured = by[(label, n)]
                    want = share * ht.SLOT_S
                    t, path = min(p['frames'], key=lambda f: abs(f[0] - want))
                    got = cv2.imread(path)
                    if got is not None:
                        im = got
                        u = at + t
                        i = bisect.bisect_left(measured, u)
                        near = min((abs(measured[j] - u) for j in (i - 1, i) if 0 <= j < len(measured)), default=9)
                        text = f'{label} {n} t={t:.2f}s'
                        if near > 0.06:
                            im = (im * 0.35 + 90).astype(np.uint8)
                            text += ' MASKED: panel not measured'
                h = int(im.shape[0] * W / im.shape[1])
                im = cv2.resize(im, (W, h))
                cv2.putText(im, text, (6, 22), cv2.FONT_HERSHEY_SIMPLEX, 0.55, (0, 255, 255), 2)
                cells.append(im)
            hh = min(c.shape[0] for c in cells)
            row = [cells[0][:hh]]
            for c in cells[1:]:
                row += [np.full((hh, 6, 3), 255, np.uint8), c[:hh]]
            rows.append(np.hstack(row))
        cv2.imwrite(str(dest / f'{n}.jpg'), np.vstack(rows), [cv2.IMWRITE_JPEG_QUALITY, 85])
        print(dest / f'{n}.jpg')
    return 0


def dry(a):
    """No VR: the plan, the halves and the schedule's room for the film's lead."""
    steps, problems = ht.plan(a.kf)
    ok = not problems and len(steps) == 14
    print(f'plan: {len(steps)} motions;', '; '.join(problems) or 'no problems')
    for half, ks in HALVES.items():
        names = [steps[k]['name'] for k in ks]
        gaps = [steps[b]['start'] - (steps[a_]['start'] + steps[a_]['duration']) for a_, b in zip(ks, ks[1:])]
        print(f'{half}: {names}; free before each {min(gaps):.1f} s (film lead {LEAD_S} s)')
        ok &= min(gaps) >= LEAD_S
    r = parse_run('main:slow=C:/x.exe')
    ok &= r['label'] == 'main' and r['half'] == 'slow'
    print('dry check', 'PASSED' if ok else 'FAILED')
    return 0 if ok else 1


def judge_awake(seen, t0, t1, t2):
    """(failure or None, sway levels, seconds to the control's time-out or None, levels after the wake) from (time, level)
    readings: sway t0..t1, head still t1..t2, woken at t2. The first second of sway and of the wake are left out (SteamVR's
    level follows the poses within a frame or two, the first readings may still be the wake's)."""
    sway = [v for t, v in seen if t0 + 1.0 <= t <= t1]
    outs = [t - t1 for t, v in seen if t1 < t <= t2 and v == 2]
    after = [v for t, v in seen if t > t2 + 0.5]
    still_out = outs[0] if outs else None
    if not sway or any(v != 1 for v in sway):
        return 'the sway did not keep the headset in use', sway, still_out, after
    if still_out is None:
        return 'the control never timed out, so the reading proves nothing', sway, still_out, after
    if after and after[-1] != 1:
        return 'the wake did not bring the headset back in use', sway, still_out, after
    return None, sway, still_out, after


def awake_check(a):
    """With a test app running in the sandbox (no VRChat needed): SteamVR's own activity level of the headset (activity.py),
    read every 0.25 s. One wake, then the head held at stick-turn's first pose with only the sway for --hold-s: every reading
    must be "in use" (1). Then the control: the head left still, SteamVR must time the interaction out (2) within --still-s
    (it did 10 s after the last move on 2026-12-21), which proves the reading is the one the app pauses on; a wake ends it.
    The app's own "headset worn=false" lines are only reported: it writes them once VRChat runs, and the control makes one."""
    import threading
    import activity as av
    ht.OWNER = a.owner
    call = ht.Fast(a.owner)
    track = ht.Track(Path(a.kf) / 'stick-turn-slow.json')
    import preflight as p

    def wake():
        for k in range(4):
            call(action='pose', device='head', position=list(p.HEAD), rotation=list(p.pitch_q(-35 + (3 if k % 2 else -3))), duration_s=0)
            time.sleep(0.25)

    def attempt(probe, scale):
        ht.SWAY_M, ht.SWAY_DEG = base_m * scale, base_deg * scale
        seen, stop = [], threading.Event()

        def sample():
            while not stop.is_set():
                seen.append((time.perf_counter(), probe.level()))
                time.sleep(0.25)
        wake()
        since = ht.utc(time.time())
        t0 = time.perf_counter()
        th = threading.Thread(target=sample, daemon=True)
        th.start()
        try:
            ht.sway_until(call, track, t0 + a.hold_s)
            t1 = time.perf_counter()
            while time.perf_counter() < t1 + a.still_s and not any(t > t1 and v == 2 for t, v in seen):
                time.sleep(0.25)
            t2 = time.perf_counter()
            wake()
            time.sleep(1.5)
        finally:
            stop.set()
            th.join()
        verdict, sway, still_out, after = judge_awake(seen, t0, t1, t2)
        lines = ht.log_lines(Path(a.logs), since)
        off = [l for l in lines if 'headset worn=false' in l]   # the control makes one when the app logs at all
        control = f'timed out after {still_out:.1f} s' if still_out is not None else f'no time-out in {a.still_s:.0f} s'
        print(f"awake-check x{scale:g} (+-{ht.SWAY_M * 1000:.0f} mm, +-{ht.SWAY_DEG:.0f} deg): {a.hold_s:.0f} s of sway: "
              f"{len(sway)} readings, levels {sorted(set(sway))}; head still: {control}; after the wake {sorted(set(after))}; "
              f"app log lines {len(lines)}, 'headset worn=false' {len(off)}", flush=True)
        return verdict

    base_m, base_deg = ht.SWAY_M, ht.SWAY_DEG
    probe = av.Activity()
    try:
        for scale in a.scales:
            verdict = attempt(probe, scale)
            if not verdict:
                break
            print(f'awake-check x{scale:g} FAILED: {verdict}', flush=True)
            if 'control' in verdict or 'wake' in verdict:
                return 1          # the reading itself is in doubt: a larger sway proves nothing
    finally:
        probe.close()
        ht.SWAY_M, ht.SWAY_DEG = base_m, base_deg
    if verdict:
        return 1
    if a.scale_out:
        Path(a.scale_out).write_text(f'{scale:g}\n', encoding='utf-8')
    print('awake-check PASSED')
    return 0


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ask.add_subparsers(dest='cmd', required=True)
    d = sub.add_parser('dry')
    d.add_argument('--kf', required=True)
    t = sub.add_parser('turn')
    t.add_argument('--kf', required=True)
    t.add_argument('--owner', required=True)
    t.add_argument('--out', required=True)
    t.add_argument('--run', action='append', required=True)
    t.add_argument('--budget-s', type=float, default=17 * 60)
    t.add_argument('--right-at', type=float, nargs=3, default=[0.22, 1.25, -0.33])
    t.add_argument('--settle-s', type=float, default=20.0, help="seconds after an app's start before VRChat's camera is opened fresh")
    t.add_argument('--sway-scale', type=float, default=1.0, help="the head's sway size (x 5 mm, 1 deg) the dry run's awake-check passed with")
    w = sub.add_parser('awake-check', help='dry run, SteamVR only: the head-still sway keeps the headset worn for the app')
    w.add_argument('--kf', required=True)
    w.add_argument('--owner', required=True)
    w.add_argument('--logs', required=True)
    w.add_argument('--hold-s', type=float, default=25.0)
    w.add_argument('--still-s', type=float, default=20.0)
    w.add_argument('--scales', type=float, nargs='+', default=[1.0, 3.0], help='sway sizes tried in order (x the 5 mm, 1 deg sway)')
    w.add_argument('--scale-out', help='the first size that kept the headset in use, for turn --sway-scale')
    s = sub.add_parser('sheets')
    s.add_argument('--out', required=True)
    s.add_argument('--labels', required=True)
    a = ask.parse_args()
    return {'dry': dry, 'turn': run, 'sheets': sheets, 'awake-check': awake_check}[a.cmd](a)


if __name__ == '__main__':
    sys.exit(main())
