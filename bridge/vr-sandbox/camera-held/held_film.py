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
import fpshold  # noqa: E402
import calswitch  # noqa: E402

FILM_HZ = 12.0
FILM_SCALE = 4         # the probe's downscale of VRChat's eye texture: 3168 x 3456 / 4 = the calibrated 792 x 864 film
LEAD_S = 6.0           # the film starts this long before its motion's slot
SHEET_AT = (0.1, 0.3, 0.5, 0.7, 0.9)   # frames on a sheet, as shares of the motion
HALVES = {'slow': list(range(0, 14, 2)), 'fast': list(range(1, 14, 2))}


def parse_run(s):
    """label:half[@fps]=exe; with @fps VRChat is held near that frame rate for the run (fpshold.py)."""
    head, exe = s.split('=', 1)
    label, half = head.split(':')
    fps = None
    if '@' in half:
        half, f = half.split('@')
        fps = float(f)
    if half not in HALVES:
        raise SystemExit(f'{s}: half must be slow or fast')
    return {'label': label, 'half': half, 'exe': Path(exe), 'fps': fps}


def film_scale_auto(film_dir, owner):
    """The probe scale that films VRChat's left eye at about 792 px wide, from one frame at scale 4 (the eye texture follows the
    sandbox's render target and SteamVR's own resolution choice)."""
    import cv2
    import preflight
    film_dir.mkdir(parents=True, exist_ok=True)
    prefix = film_dir / 'scale-check'
    preflight.run_probe([str(preflight.FILM_PROBE), str(prefix), '1', '0.5', '4', 'left', '85'], preflight.child_env(owner),
                        film_dir / 'probe-scale-check', 60)
    shots = sorted(film_dir.glob('scale-check*left*.jpg'))
    im = cv2.imread(str(shots[-1])) if shots else None
    if im is None:
        return None, None
    eye = (im.shape[1] * 4, im.shape[0] * 4)
    return max(1, round(eye[0] / 792)), eye


def aliased(steps, kf):
    """The motions' names from the keyframes' alias.json (a set played in the guide's slots), else the slots' own."""
    f = Path(kf) / 'alias.json'
    if f.is_file():
        alias = json.loads(f.read_text(encoding='utf-8'))
        for s in steps:
            s['name'] = alias.get(s['name'], s['name'])
    return steps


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
        pr = preflight.run_probe([str(preflight.FILM_PROBE), str(prefix), str(frames), f'{dur:.2f}', str(FILM_SCALE), 'left', '85'],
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
    steps = aliased(steps, a.kf)
    runs = [parse_run(s) for s in a.run]
    if any(r['fps'] for r in runs) and not (a.fps_file and a.fps_log):
        raise SystemExit('@fps runs need --fps-file and --fps-log (fpshold.py run)')
    for r in runs:
        if not r['exe'].is_file():
            raise SystemExit(f"{r['exe']} missing")
    call = ht.Fast(a.owner)
    call.last['right'] = (list(a.right_at), [1, 0, 0, 0])
    began = time.monotonic()
    report = {'owner': a.owner, 'runs': []}
    global FILM_SCALE
    if a.film_scale == 'auto':
        scale, eye = film_scale_auto(out / 'film', a.owner)
        FILM_SCALE = scale or FILM_SCALE
        report['film_scale'] = {'scale': FILM_SCALE, 'eye': eye}
        print(f'film: VRChat\'s left eye {eye}, filmed at 1/{FILM_SCALE}', flush=True)
    else:
        FILM_SCALE = int(a.film_scale)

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
        fps = run_['fps']
        if a.fps_file:
            # Held for the whole run, the app's start included: what a GPU-bound VRChat gives everything beside it.
            Path(a.fps_file).write_text(f'{fps or 0:g}\n', encoding='utf-8')
        if fps:
            asked = time.time()
            while time.time() < asked + a.fps_settle_s and not fpshold.settled(a.fps_log, fps, asked):
                time.sleep(1.0)
            say(f'{tag}: VRChat at {fpshold.rate_between(a.fps_log, time.time() - 4, time.time())} fps for {fps:g} '
                f'({"settled" if fpshold.settled(a.fps_log, fps, asked) else "NOT settled"} after {time.time() - asked:.0f} s)')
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
            item = {'k': k, 'name': s['name'], 'held_before': held, 'play': r, 'film': film, 'frames': shots,
                    'fps_target': fps, 'fps_controller': fpshold.rate_between(a.fps_log, at, at + ht.SLOT_S) if a.fps_log else None}
            played.append(item)
            say(f'{tag} {s["name"]}: {r}, {held}, {len(shots)} frames, VRChat {item["fps_controller"]} fps')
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
    if a.fps_file:
        Path(a.fps_file).write_text('0\n', encoding='utf-8')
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
    order = {n: p['k'] for (_, n), (p, _, _) in by.items()}
    names = sorted(order, key=lambda n: order[n])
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
    ok &= r['label'] == 'main' and r['half'] == 'slow' and r['fps'] is None
    r = parse_run('main20:slow@20=C:/x.exe')
    ok &= r['label'] == 'main20' and r['half'] == 'slow' and r['fps'] == 20.0
    around = HERE.parent / 'turns' / 'kf-around'
    if around.is_dir():
        st, pr = ht.plan(around)
        names = [x['name'] for x in aliased(st, around)]
        ok &= not pr and [names[k] for k in HALVES['slow']] == ['walk-half', 'walk-full', 'body-half', 'body-full', 'stick-full', 'stick-turn', 'sideways']
    print('dry check', 'PASSED' if ok else 'FAILED')
    return 0 if ok else 1


IN_USE = (1, 2)   # EDeviceActivityLevel the app counts as worn (orbiters-openvr Activity::in_use); a still head goes to 0


def worn_events(lines):
    """(unix second, worn) from the app's "headset worn=" lines (whole seconds: the event is within the second after)."""
    import calendar
    out = []
    for l in lines:
        if 'headset worn=' in l and l[:20].endswith('Z'):
            t = calendar.timegm(time.strptime(l[:20], '%Y-%m-%dT%H:%M:%SZ'))
            out.append((float(t), 'headset worn=true' in l))
    return out


def judge_awake(seen, events, t0, t1, t2):
    """(failure or None, facts) from SteamVR's activity readings `seen` [(unix, level)] and the app's own `events`
    [(unix second, worn)]: sway t0..t1, head still t1..t2, woken at t2. The sway must keep both sources in use (its first
    second left out: the wake's), the still head must go off in one of them (the control: proves the reading), the wake
    must bring it back."""
    sway = [v for t, v in seen if t0 + 1.0 <= t <= t1]
    sway_off = [t for t, w in events if not w and t0 + 1.0 <= t <= t1 - 1.0]
    outs = sorted([t - t1 for t, v in seen if t1 < t <= t2 and v not in IN_USE] +
                  [t - t1 for t, w in events if not w and t1 - 1.0 <= t <= t2])
    after = [v for t, v in seen if t > t2 + 0.5]
    back = [t for t, w in events if w and t >= t2 - 1.0]
    facts = {'sway_levels': sorted(set(sway)), 'sway_readings': len(sway), 'app_off_in_sway': len(sway_off),
             'still_off_after_s': round(outs[0], 1) if outs else None, 'after_levels': sorted(set(after)), 'app_back': bool(back)}
    if any(v not in IN_USE for v in sway) or sway_off:
        return 'the sway did not keep the headset in use', facts
    if not sway and not events:
        return 'no reading at all (SteamVR probe and app log both silent)', facts
    if not outs:
        return 'the control never went off, so the reading proves nothing', facts
    if (after and after[-1] not in IN_USE) or (not after and not back):
        return 'the wake did not bring the headset back in use', facts
    return None, facts


def awake_check(a):
    """With a test app running in the sandbox (no VRChat needed), two readings of whether the headset is worn: SteamVR's
    activity level (activity.py, every 0.25 s; the app counts levels 1 and 2 as worn) and the app's own "headset worn=" lines.
    One wake, then the head held at stick-turn's first pose with only the sway for --hold-s: both must stay worn. Then the
    control: the head left still must go off (SteamVR's Idle, 10 s after the last move) within --still-s, which proves the
    readings are the ones the app pauses on; a wake brings it back. A failed sway tries the next --scales size."""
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
                if probe:
                    seen.append((time.time(), probe.level()))
                time.sleep(0.25)
        wake()
        since = ht.utc(time.time() - 2)
        th = threading.Thread(target=sample, daemon=True)
        th.start()
        try:
            t0 = time.time()
            ht.sway_until(call, track, time.perf_counter() + a.hold_s)
            t1 = time.time()

            def went_off():
                return (any(t > t1 and v not in IN_USE for t, v in seen) or
                        any(not w and t >= t1 - 1.0 for t, w in worn_events(ht.log_lines(Path(a.logs), since))))
            while time.time() < t1 + a.still_s and not went_off():
                time.sleep(0.5)
            t2 = time.time()
            wake()
            time.sleep(2.5)
        finally:
            stop.set()
            th.join()
        events = worn_events(ht.log_lines(Path(a.logs), since))
        verdict, facts = judge_awake(seen, events, t0, t1, t2)
        record.append({'scale': scale, 't0': t0, 't1': t1, 't2': t2, 'seen': seen, 'events': events, 'facts': facts, 'verdict': verdict})
        print(f"awake-check x{scale:g} (+-{ht.SWAY_M * 1000:.0f} mm, +-{ht.SWAY_DEG:.0f} deg), {a.hold_s:.0f} s of sway: {facts}", flush=True)
        return verdict

    base_m, base_deg = ht.SWAY_M, ht.SWAY_DEG
    record = []
    try:
        probe = av.Activity()
    except Exception as e:   # the app's own log still decides
        print('awake-check: no SteamVR activity probe:', e, flush=True)
        probe = None
    try:
        for scale in a.scales:
            verdict = attempt(probe, scale)
            if not verdict:
                break
            print(f'awake-check x{scale:g} FAILED: {verdict}', flush=True)
            if 'sway' not in verdict:
                return 1          # the reading itself is in doubt: a larger sway proves nothing
    finally:
        if probe:
            probe.close()
        ht.SWAY_M, ht.SWAY_DEG = base_m, base_deg
        if a.scale_out:
            Path(a.scale_out).with_name('awake-check.json').write_text(json.dumps(record), encoding='utf-8')
    if verdict:
        return 1
    if a.scale_out:
        Path(a.scale_out).write_text(f'{scale:g}\n', encoding='utf-8')
    print('awake-check PASSED')
    return 0


def sway(a):
    """The head at stick-turn's first pose with the sway only, for --seconds (keeps the headset in use while something else
    measures)."""
    ht.OWNER = a.owner
    call = ht.Fast(a.owner)
    track = ht.Track(Path(a.kf) / 'stick-turn-slow.json')
    ht.sway_until(call, track, time.perf_counter() + a.seconds)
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
    t.add_argument('--fps-file', help="fpshold.py's --target-file: each run's @fps written there (0 without)")
    t.add_argument('--fps-log', help="fpshold.py's --log: the rate read back")
    t.add_argument('--fps-settle-s', type=float, default=60.0)
    t.add_argument('--film-scale', default='4', help="the probe's downscale, or auto (one frame read first)")
    t.add_argument('--sway-scale', type=float, default=1.0, help="the head's sway size (x 5 mm, 1 deg) the dry run's awake-check passed with")
    w = sub.add_parser('awake-check', help='dry run, SteamVR only: the head-still sway keeps the headset worn for the app')
    w.add_argument('--kf', required=True)
    w.add_argument('--owner', required=True)
    w.add_argument('--logs', required=True)
    w.add_argument('--hold-s', type=float, default=25.0)
    w.add_argument('--still-s', type=float, default=20.0)
    w.add_argument('--scales', type=float, nargs='+', default=[1.0, 3.0], help='sway sizes tried in order (x the 5 mm, 1 deg sway)')
    w.add_argument('--scale-out', help='the first size that kept the headset in use, for turn --sway-scale')
    w = sub.add_parser('sway')
    w.add_argument('--kf', required=True)
    w.add_argument('--owner', required=True)
    w.add_argument('--seconds', type=float, default=70.0)
    s = sub.add_parser('sheets')
    s.add_argument('--out', required=True)
    s.add_argument('--labels', required=True)
    a = ask.parse_args()
    return {'dry': dry, 'turn': run, 'sheets': sheets, 'awake-check': awake_check, 'sway': sway}[a.cmd](a)


if __name__ == '__main__':
    sys.exit(main())
