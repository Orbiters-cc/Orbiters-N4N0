"""The held-camera sandbox turn of batch 1227 B, round 4: the camera HELD by the right controller through every motion, the Quick
Menu verified closed by a mirror frame before each motion, all 14 motions at their written speed, the recorder re-armed per start.

    python held_turn.py dry --kf <keyframes> --shots <old turn>/shots --log <old turn>/vr-test.log
    python held_turn.py turn --kf <keyframes> --exe <test app> --logs <its logs> --out <turn folder>   (inside a granted turn only)

What went wrong in the 12-19 05:29 turn and what this does instead:
- **Speed.** play_motion's `walk` sent each pose with `duration_s=step`: the controller's HTTP server is single-threaded and its
  `pose` loops for that duration, so three devices took 3 x 50 ms per 50 ms keyframe (a third of the speed; 5 of 14 slots
  played). Here one thread sends duration-0 poses at RATE_HZ, interpolated between the keyframes on our clock; a late tick is
  skipped, never played late, so the motion keeps its written timing whatever the controller's speed (the counts are reported).
- **Mirror frames.** A `capture` through the controller holds it for the probe's run and stalls the poses; captures here run
  the sandbox's own probe.exe directly in a thread (read-only: the compositor's mirror), so a mid-motion frame costs no stall.
- **Quick Menu.** reopen.py toggled the Quick Menu blind and left it open over the panel (0 looks, the camera lying). Here a
  mirror frame before each motion must show no menu (`wear.menu_seen`); seen: one left menu press, a new frame; still seen: that
  motion is skipped (the turn goes on). Never a press without a frame saying a menu is open.
- **Held.** The grip went 0 then 1 at the camera's opening place while VRChat's panel lay elsewhere: VRChat never took it (our
  reckon believed it did: `taken: Some(1)`; camera-reposition.jsonl's three puts all `held: None`). Here the right grip stays at
  1 from the take to the end (app restarts included), and a recording plays only once N4N0's marks confirm the panel in the right
  hand (`held_state`); if not, one re-take at the panel's measured place.
- **Recorder.** One-shot by design: re-armed (`calibration_check` true in the stand-in's settings) before each app start.
- **Schedule.** The scorer cuts motions by the guide's clock (8 s ready, then 14 slots of 8 s). Each carry takes two
  recordings: the slow slots, then the fast ones; the free slot before each played one holds the pose-in and the menu check.
"""
import argparse
import json
import math
import os
import re
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
PF = HERE.parent / 'sandbox-preflight'
sys.path.insert(0, str(PF))

OWNER = 'b1227/camera-held'
ORDER = ['wrist-roll', 'wrist-flicks', 'head-orbit', 'both', 'stick-turn', 'snap-turn', 'sideways']
SLOTS = [f'{m}-{s}' for m in ORDER for s in ('slow', 'fast')]
READY_S, SLOT_S, RECORDING_S = 8.0, 8.0, 120.0
RATE_HZ = 60.0
MID_AT = 0.5          # the mid-motion frame, as a share of the motion
DEVICES = ('head', 'left', 'right')
CARRIES = ('device', 'frame', 'turn')


def slot_start(k):
    return READY_S + SLOT_S * k


# ---- keyframes ---------------------------------------------------------------------------------------------------------

def plan(kf):
    """The 14 motions in the guide's order: each file there, three devices and the stick on every keyframe, 8 s long."""
    out, problems = [], []
    for k, name in enumerate(SLOTS):
        f = Path(kf) / f'{name}.json'
        if not f.is_file():
            problems.append(f'{name}: missing')
            continue
        d = json.loads(f.read_text(encoding='utf-8'))
        frames, step = d['frames'], float(d['step_s'])
        duration = (len(frames) - 1) * step
        if not all(all(dev in fr and len(fr[dev]['position']) == 3 and len(fr[dev]['rotation']) == 4 for dev in DEVICES) and 'stick_x' in fr for fr in frames):
            problems.append(f'{name}: a keyframe lacks a device or the stick')
        if abs(duration - SLOT_S) > 0.1:
            problems.append(f'{name}: {duration:.2f} s, not the slot\'s {SLOT_S} s')
        out.append({'k': k, 'name': name, 'keyframes': len(frames), 'step': step, 'duration': duration, 'start': slot_start(k), 'path': f})
    if slot_start(len(SLOTS) - 1) + SLOT_S > RECORDING_S + 0.5:
        problems.append('the schedule runs past the recording')
    return out, problems


class Track:
    """A motion's keyframes, read at any time: positions linear, rotations normalized-linear (the same hemisphere)."""

    def __init__(self, path):
        d = json.loads(Path(path).read_text(encoding='utf-8'))
        self.frames, self.step = d['frames'], float(d['step_s'])
        self.duration = (len(self.frames) - 1) * self.step

    def at(self, t):
        n = len(self.frames)
        i = max(0, min(n - 2, int(t / self.step)))
        u = max(0.0, min(1.0, (t - i * self.step) / self.step))
        a, b = self.frames[i], self.frames[i + 1]
        out = {}
        for dev in DEVICES:
            pa, pb = a[dev]['position'], b[dev]['position']
            qa, qb = a[dev]['rotation'], b[dev]['rotation']
            if sum(x * y for x, y in zip(qa, qb)) < 0:
                qb = [-x for x in qb]
            q = [x + (y - x) * u for x, y in zip(qa, qb)]
            norm = math.sqrt(sum(x * x for x in q)) or 1.0
            out[dev] = ([x + (y - x) * u for x, y in zip(pa, pb)], [x / norm for x in q])
        return out

    def stick(self, t):
        return float(self.frames[max(0, min(len(self.frames) - 1, int(t / self.step)))]['stick_x'])


def wait_until(due, clock=time.perf_counter, sleep=time.sleep):
    """Until `due` on `clock`: slept while more than 20 ms remain (Windows' sleep has a 15.6 ms grain on Python 3.10), then spun."""
    while True:
        left = due - clock()
        if left <= 0:
            return
        sleep(left - 0.02) if left > 0.02 else sleep(0)


# The sandbox reads a headset whose pose does not change for a while as taken off, and the app then pauses: no tools placed, the
# looks searching where they last lay (round 5: every look of wrist-flicks fast lost so, in all three carries). 2026-12-21 (camera-
# solve round 3, launch 2): a 1 mm sway of the position alone did NOT keep it worn: SteamVR ended the headset's interaction 10 s
# after the last wake() step (2 cm, 6 deg) in every head-still motion (stick turn, snap turn, sideways), in every run, and the app
# paused ("headset worn=false"). The sway is now 1 cm across and 2 deg of pitch at 0.5 Hz (a still person's head moves more), sent
# from the film's lead on, and the dry run proves it keeps the headset worn (held_film.py awake-check) before VRChat launches.
SWAY_M = 0.005
SWAY_DEG = 1.0
SWAY_HZ = 0.5


def swayed(p, q, t):
    """The head's pose `p`, `q` ([w, x, y, z]) with the sway at time t: side to side and a pitch nod, both sines."""
    s = math.sin(2 * math.pi * SWAY_HZ * t)
    h = math.radians(SWAY_DEG * math.cos(2 * math.pi * SWAY_HZ * t)) / 2
    c, x = math.cos(h), math.sin(h)
    w0, x0, y0, z0 = q
    # q * (cos h, sin h, 0, 0): a pitch about the head's own x.
    q2 = [w0 * c - x0 * x, w0 * x + x0 * c, y0 * c + z0 * x, z0 * c - y0 * x]
    return [p[0] + SWAY_M * s, p[1], p[2]], q2


def jittered(p, t):
    """Kept for callers of the old name: the position part of the sway."""
    return [p[0] + SWAY_M * math.sin(2 * math.pi * SWAY_HZ * t), p[1], p[2]]


def sway_until(call, track, at, clock=time.perf_counter, sleep=time.sleep, every=0.05):
    """The film's lead: the head at the motion's first pose, swaying, until `at` (on `clock`)."""
    p0, q0 = track.at(0.0)['head']
    while clock() < at - every:
        t = clock() - at
        p, q = swayed(p0, q0, t)
        call(action='pose', device='head', position=p, rotation=q, duration_s=0)
        sleep(every)


def play(call, track, at, rate=RATE_HZ, clock=time.perf_counter, sleep=time.sleep, mid=None):
    """Plays `track` from `at` (on `clock`) on its written timing: each tick sends the three devices' poses for the clock's time
    then (never for a tick's), duration 0, and the stick when it changes; ticks every 1/rate at most. A slow controller lowers
    the rate the poses change at, never the motion's speed. `mid`: called once at MID_AT."""
    period = 1.0 / rate
    sway_until(call, track, at, clock, sleep)
    wait_until(at, clock, sleep)
    sent = 0
    gaps = []
    stick = 0.0
    fired = None
    last = None
    while True:
        t = clock() - at
        if t > track.duration:
            t = track.duration
        for dev, (p, q) in track.at(t).items():
            if dev == 'head':
                p, q = swayed(p, q, t)
            call(action='pose', device=dev, position=p, rotation=q, duration_s=0)
        s = track.stick(t)
        if s != stick:
            call(action='input', device='right', input='stick_x', value=s, duration_s=0)
            stick = s
        sent += 1
        if last is not None:
            gaps.append(t - last)
        last = t
        if mid is not None and fired is None and t >= track.duration * MID_AT:
            fired = threading.Thread(target=mid, daemon=True)
            fired.start()
        if t >= track.duration:
            break
        wait_until(at + (math.floor(t / period) + 1) * period, clock, sleep)
    if stick:
        call(action='input', device='right', input='stick_x', value=0.0, duration_s=0)
    ended = clock() - at
    if fired:
        fired.join(timeout=25)
    gaps.sort()
    return {'sent': sent, 'rate_hz': round(sent / max(track.duration, 1e-6), 1), 'gap_p95_ms': round(1000 * gaps[int(0.95 * (len(gaps) - 1))], 1) if gaps else None,
            'ended_s': round(ended, 3)}


# ---- the sandbox --------------------------------------------------------------------------------------------------------

class Fast:
    """The controller's request path with the journal and the lease read once (sandbox.remote reads both files per call)."""

    def __init__(self, owner=OWNER):
        import preflight
        sb = preflight.sandbox
        j = sb.read_journal()
        if not j:
            raise SystemExit('no sandbox session')
        o, t = sb.lease_args(owner)
        if not o or not t:
            raise SystemExit(f'{owner} holds no turn')
        self.url = f'http://127.0.0.1:{sb.PORT}/'
        self.headers = {'Authorization': 'Bearer ' + j['token'], 'Content-Type': 'application/json'}
        self.lease = {'lease_owner': o, 'lease_token': t}
        self.retried = 0
        self.last = {}

    def __call__(self, **args):
        if args.get('action') == 'pose':
            self.last[args['device']] = (list(args['position']), list(args['rotation']))
        body = json.dumps({**args, **self.lease}).encode()
        for attempt in range(4):
            try:
                with urllib.request.urlopen(urllib.request.Request(self.url, data=body, headers=self.headers), timeout=10) as r:
                    return json.load(r)
            except urllib.error.HTTPError:
                raise
            except (urllib.error.URLError, ConnectionError, TimeoutError):
                self.retried += 1
                time.sleep(0.01 * (attempt + 1))
        return None


def capture(out, name):
    """A mirror frame by the sandbox's own probe.exe, not through the controller (no stall of the poses): the left eye at half
    size as JPEG, the PNGs removed. (path, unix time) or (None, why)."""
    import cv2
    import preflight
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    prefix = out / name
    began = time.time()
    try:
        r = subprocess.run([str(preflight.sandbox.ROOT / 'probe.exe'), 'capture', str(prefix)], capture_output=True, text=True, timeout=20,
                           creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
    except subprocess.TimeoutExpired:
        return None, 'probe timed out'
    try:
        if r.returncode:
            return None, (r.stderr or '')[:160]
        im = cv2.imread(f'{prefix}-left.png')
        if im is None:
            return None, 'no left eye'
        jpg = out / f'{name}.jpg'
        cv2.imwrite(str(jpg), cv2.resize(im, (im.shape[1] // 2, im.shape[0] // 2)), [cv2.IMWRITE_JPEG_QUALITY, 85])
        return jpg, began
    finally:
        for eye in ('left', 'right'):
            Path(f'{prefix}-{eye}.png').unlink(missing_ok=True)


def menu_seen(jpg):
    import cv2
    import wear
    im = cv2.imread(str(jpg))
    return 'unreadable' if im is None else wear.menu_seen(im)


# ---- held, from the app's log --------------------------------------------------------------------------------------------

KEPT = re.compile(r'camera keeper: (\d+) measures kept, \d+ not .*?held (Some\((\d)\)|None)')


def held_state(lines):
    """'held right (marks)': N4N0's marks measured VRChat's panel where the right hand carries it; 'held right (believed only)':
    our reckon took it, nothing measured it since; 'not held'. From vr-test.log lines, oldest first."""
    believed, marks = None, None
    for line in lines:
        if 'camera reckon: opened' in line:
            believed, marks = None, None
        elif 'camera reckon: Happened' in line:
            if 'taken: Some(1)' in line:
                believed, marks = 'right', None
            elif 'let_go: Some(1)' in line or 'closed: true' in line:
                believed, marks = None, None
        elif 'the marks say the panel is in the right hand' in line:
            believed, marks = 'right', 'right'
        elif 'the marks say the panel is lying' in line:
            believed, marks = None, 'lying'
        else:
            m = KEPT.search(line)
            if m:
                believed = 'right' if m.group(3) == '1' else (None if m.group(2) == 'None' else 'left')
                if int(m.group(1)) > 0:
                    marks = believed or 'lying'
    if marks == 'right':
        return 'held right (marks)'
    if believed == 'right':
        return 'held right (believed only)'
    return 'not held'


PANEL = re.compile(r'panel Matrix34 \{ m: \[\[([^\]]+)\], \[([^\]]+)\], \[([^\]]+)\]\] \}')


def panel_now(lines):
    """VRChat's panel in the room (3 rows of 4) where the latest opening laid it."""
    opened = [l for l in lines if 'camera reckon: opened' in l]
    if not opened:
        return None
    m = PANEL.search(opened[-1])
    return [[float(x) for x in row.split(',')] for row in m.groups()] if m else None


def grip_point(panel):
    """Where the right controller takes the panel: its middle, 3 cm on the side of the eyes (VRChat's grab needs the hand on it;
    preflight's CAMERA_RIGHT is 34 cm from where the panel opens, so its --held right never took it in VRChat)."""
    return [panel[i][3] + 0.03 * panel[i][2] for i in range(3)]


def app_menu(lines):
    """'closed', or what the app reads open: its latest Quick Menu reading and its latest headset line (VRChat's main menu)."""
    for line in reversed(lines):
        if 'quick menu: tabs found' in line:
            if 'taken as Closed' not in line:
                return 'Quick Menu'
            break
    for line in reversed(lines):
        if 'headset worn=' in line:
            return 'main menu' if 'main=true' in line else ('Quick Menu' if 'menu=Closed' not in line else 'closed')
    return 'closed'


def judge(jpg, lines):
    """Whether a motion may start on this frame: no menu seen; and whether the camera is held."""
    seen = menu_seen(jpg)
    return {'menu': seen, 'start': seen == 'nothing', 'held': held_state(lines)}


def moves_of(logs):
    f = Path(logs) / 'camera-reposition.jsonl'
    out = []
    if f.is_file():
        for l in f.read_text(encoding='utf-8').splitlines():
            if l.strip():
                m = json.loads(l)
                # The jsonl is dated by the app's clock (ns since boot); the log by UTC: matched by the file's order only.
                out.append(m)
    return out


def nudge(call, by=0.02):
    """The right hand moved a little and back: a held panel goes with it, so the marks can tell held from lying."""
    p, q = call.last.get('right', (None, None))
    if p is None:
        return
    for dy in (by, 0.0):
        call(action='pose', device='right', position=[p[0], p[1] + dy, p[2]], rotation=q, duration_s=0)
        time.sleep(0.35)


MARKS_AT = re.compile(r'camera reposition: look \d+ \(kept.*?Marks at \[([^\]]+)\]')


def marks_at(lines):
    """Where N4N0's marks last measured VRChat's panel (its middle, metres), from the newest look."""
    for line in reversed(lines):
        m = MARKS_AT.search(line)
        if m:
            return [float(x) for x in m.group(1).split(',')]
    return None


def take_right(call, logs, say=print):
    """The right controller onto VRChat's panel (where the marks last saw it), the left grip released, the right grip held, 1.5 s
    to settle, moved 5 cm, the headset kept awake throughout (it reads "taken off" 20 s after its pose last changed, and the
    reading stops): 'held right (marks)' once our keeper keeps measures with the panel in that hand. Proven live 06:50."""
    import preflight as p
    stop = threading.Event()
    def awake():
        k = 0
        while not stop.is_set():
            call(action='pose', device='head', position=list(p.HEAD), rotation=list(p.pitch_q(-34 if k % 2 else -36)), duration_s=0)
            k += 1
            time.sleep(0.25)
    th = threading.Thread(target=awake, daemon=True)
    th.start()
    try:
        time.sleep(1.0)
        middle = marks_at(log_lines(logs)) or [r[3] for r in (panel_now(log_lines(logs)) or [[0, 0, 0, -0.1], [0, 0, 0, 1.19], [0, 0, 0, -0.25]])]
        at = [middle[0], middle[1] + 0.026, middle[2] + 0.015]
        say('take: right controller to', [round(x, 3) for x in at])
        call(action='input', device='right', input='grip', value=0.0, duration_s=0)
        call(action='pose', device='right', position=at, rotation=[1, 0, 0, 0], duration_s=0.4)
        call(action='input', device='left', input='grip', value=0.0, duration_s=0)
        time.sleep(0.6)
        call(action='input', device='right', input='grip', value=1.0, duration_s=0)
        time.sleep(1.5)
        since = utc(time.time() - 1)
        call(action='pose', device='left', position=list(p.LEFT), rotation=[1, 0, 0, 0], duration_s=0.3)
        call(action='pose', device='right', position=[at[0] + 0.05, at[1], at[2]], rotation=[1, 0, 0, 0], duration_s=0.6)
        end = time.time() + 8
        while time.time() < end:
            state = held_state(log_lines(logs, since))
            if state == 'held right (marks)':
                return state
            time.sleep(0.5)
        return held_state(log_lines(logs, since))
    finally:
        stop.set()
        th.join(timeout=2)


def log_lines(logs, since=None):
    f = Path(logs) / 'vr-test.log'
    if not f.is_file():
        return []
    lines = f.read_text(encoding='utf-8', errors='replace').splitlines()
    return [l for l in lines if since is None or l[:20] >= since]


def utc(t):
    return time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime(t))


# ---- recordings --------------------------------------------------------------------------------------------------------

def looks_per_slot(jsonl):
    """The differential picture's measured looks per slot (k = 0..13), as the scorer counts them (four marks or more)."""
    lines = [json.loads(l) for l in Path(jsonl).read_text(encoding='utf-8').splitlines() if l.strip()]
    t0 = lines[0]['t']
    out = [0] * len(SLOTS)
    for r in lines:
        if r.get('k') != 'd' or (r.get('nm') or 0) < 4 or not any(x is not None for x in (r.get('mr') or [])):
            continue
        s = (r['t'] - t0) / 1e9
        k = int((s - READY_S) // SLOT_S)
        if 0 <= k < len(SLOTS):
            out[k] += 1
    return out


def dry(a):
    ok = True
    steps, problems = plan(a.kf)
    print(f'plan: {len(steps)} motions in the guide\'s order;', 'problems: ' + '; '.join(problems) if problems else 'no problems')
    ok &= not problems and len(steps) == 14
    for s in steps:
        print(f"  slot {s['k']:2} at {s['start']:5.1f} s  {s['name']:19} {s['keyframes']} keyframes x {s['step']:.3f} s = {s['duration']:.2f} s")
    halves = {'slow': [s['k'] for s in steps if s['k'] % 2 == 0], 'fast': [s['k'] for s in steps if s['k'] % 2 == 1]}
    print('recordings per carry:', {h: [SLOTS[k] for k in ks] for h, ks in halves.items()})
    ok &= sorted(halves['slow'] + halves['fast']) == list(range(14))
    # Written speed: every motion on a virtual clock with a controller 4 ms a call (the 05:29 turn's 3 x 50 ms blocking walk took
    # 24 s for an 8 s motion), and one motion on the real clock with a fake call of 3 ms.
    for latency in (0.002, 0.004, 0.008):
        worst = None
        for s in steps:
            clock = [0.0]
            def call(**_):
                clock[0] += latency
            r = play(call, Track(s['path']), 0.0, clock=lambda: clock[0], sleep=lambda d: clock.__setitem__(0, clock[0] + max(d, 1e-4)))
            worst = r if worst is None or r['rate_hz'] < worst['rate_hz'] else worst
            if abs(r['ended_s'] - s['duration']) > 8 * latency + 0.02:
                ok = False
                print(f"  {s['name']}: ended at {r['ended_s']} s, written {s['duration']} s")
        print(f'virtual clock, {latency * 1000:.0f} ms a call: every motion ends on time; poses changed at {worst["rate_hz"]} Hz at worst (gap p95 {worst["gap_p95_ms"]} ms)')
    first = steps[0]
    calls = [0]
    def slow_call(**_):
        calls[0] += 1
        end = time.perf_counter() + 0.003   # a 3 ms round trip (spun: a 3 ms sleep takes 15.6 ms here)
        while time.perf_counter() < end:
            pass
    mids = []
    began = time.perf_counter()
    r = play(slow_call, Track(first['path']), began + 0.05, mid=lambda: mids.append(time.perf_counter() - began))
    print(f"real clock, 3 ms a call: {first['name']} {r} ({calls[0]} calls), mid-motion frame asked at {mids[0]:.2f} s" if mids else f'no mid frame {r}')
    ok &= abs(r['ended_s'] - first['duration']) < 0.05 and r['rate_hz'] > 55 and bool(mids)
    # The menu check on the 05:29 turn's own frames.
    lines = log_lines(Path(a.log).parent) if a.log else []
    opened = [i for i, l in enumerate(lines) if 'camera reckon: opened' in l]
    before_grip = lines[:opened[-1] + 1] if opened else []
    for name, want_start, want_held in (('frame-wrist-roll-slow-mid.jpg', False, None), ('camera-open.jpg', True, 'not held')):
        j = judge(Path(a.shots) / name, before_grip if want_held else lines)
        good = j['start'] == want_start and (want_held is None or j['held'] == want_held)
        ok &= good
        print(f"  {name}: menu {j['menu']!r} -> {'motion may start' if j['start'] else 'REFUSED'}; held {j['held']!r} {'ok' if good else 'WRONG'}")
    # Held from the log: the 05:29 turn's third run believed the take (taken: Some(1)) and no mark ever measured it.
    print(f"  the 05:29 run's log after its grip: {held_state(lines)!r} (no mark measured the take: not proof of a hold)")
    ok &= held_state(lines) != 'held right (marks)'
    synthetic = ['camera reckon: opened ...', 'camera reckon: Happened { taken: Some(1), let_go: None', 'camera keeper: 4 measures kept, 2 not (None), held Some(1), head']
    ok &= held_state(synthetic) == 'held right (marks)' and held_state(synthetic[:2]) == 'held right (believed only)'
    ok &= held_state(synthetic + ['camera keeper: the marks say the panel is lying while it was believed in the right hand: kept there']) == 'not held'
    panel = panel_now(lines)
    point = grip_point(panel) if panel else None
    print(f"  the take: the latest opening's panel at {[round(r[3], 3) for r in panel] if panel else None}, the right controller to {[round(x, 3) for x in point] if point else None}")
    ok &= bool(point) and abs(math.dist(point, [r[3] for r in panel]) - 0.03) < 1e-6
    print('dry check', 'PASSED' if ok else 'FAILED')
    return 0 if ok else 1


# ---- the turn -----------------------------------------------------------------------------------------------------------

def run(a):
    import preflight as p
    import standin_paths
    out = Path(a.out)
    shots = out / 'shots'
    logs = Path(a.logs)
    steps, problems = plan(a.kf)
    if problems:
        raise SystemExit('; '.join(problems))
    call = Fast()
    call.last['right'] = (list(a.right_at), [1, 0, 0, 0])   # where the take left the right hand (for the nudges)
    began = time.monotonic()
    report = {'recordings': [], 'skipped': [], 'repeats': []}

    def say(*x):
        print(f'[{time.monotonic() - began:6.1f}s]', *x, flush=True)

    def wake():
        for k in range(4):
            h = list(p.HEAD)
            h[0] += 0.02 * (1 if k % 2 else -1)
            call(action='pose', device='head', position=h, rotation=list(p.pitch_q(-35 + (3 if k % 2 else -3))), duration_s=0)
            time.sleep(0.25)

    def held_now(since):
        return held_state(log_lines(logs, since))

    def ensure_held(since):
        """The right grip at 1 throughout; a recording plays only once the marks see the panel in the right hand."""
        call(action='input', device='right', input='grip', value=1.0, duration_s=0)
        end = time.time() + 10
        while time.time() < end:
            wake()
            nudge(call)
            state = held_now(since)
            if state == 'held right (marks)':
                return state
        say('not seen held by the marks: one take at the panel')
        return take_right(call, logs, say)

    def start_app(carry):
        f = logs / 'camera-carry.txt'
        if carry == 'device':
            f.unlink(missing_ok=True)
        else:
            f.write_text(carry, encoding='utf-8')
        before = set((logs / 'calibration').glob('*.jsonl'))
        call(action='app_stop')
        time.sleep(1.0)
        sf = standin_paths.settings_file(OWNER)
        d = json.loads(sf.read_text('utf-8'))
        d['calibration_check'] = True
        sf.write_text(json.dumps(d, indent=2), 'utf-8')
        since = utc(time.time() - 1)
        call(action='app', app_exe=a.exe, logs=str(logs))
        end = time.time() + 40
        while time.time() < end:
            new = set((logs / 'calibration').glob('*.jsonl')) - before
            if new:
                rec = max(new)
                return rec, int(rec.stem) / 1000.0, since
            time.sleep(0.3)
        return None, None, since

    def recording(carry, ks, label):
        if time.monotonic() - began > a.budget_s:
            say(f'{label}: past the budget, not started')
            return None
        rec, start, since = start_app(carry)
        if not rec:
            say(f'{label}: no recording started')
            return None
        say(f'{label}: recording {rec.name}, carry {carry}')
        state = ensure_held(since)
        say(f'{label}: {state}')
        played = []
        for k in ks:
            s = steps[k]
            at = start + s['start']
            track = Track(s['path'])
            if time.time() > at - 2.0:
                report['skipped'].append((label, s['name'], 'no time before its slot'))
                continue
            # Into the first keyframe, then the frame that must show no menu.
            first = track.at(0.0)
            for dev, (pp, q) in first.items():
                call(action='pose', device=dev, position=pp, rotation=q, duration_s=0)
            time.sleep(0.3)
            jpg, _ = capture(shots, f'{carry}-{s["name"]}-before')
            # The picture is kept as evidence; the gate is the app's own menu reading (its Quick Menu tabs found in the eye's
            # picture, VRChat's log for the main menu): wear.menu_seen took the guide card and our tools for a menu (06:52,
            # four presses on a clear view).
            app = app_menu(log_lines(logs))
            if app != 'closed':
                say(f'{label} {s["name"]}: the app reads {app}: one menu press, a new reading')
                call(action='menu', device='left', menu='quick')
                time.sleep(1.5)
                app = app_menu(log_lines(logs))
                if app != 'closed' or time.time() > at - 0.2:
                    report['skipped'].append((label, s['name'], f'menu {app}'))
                    continue
            held = held_now(since)
            r = play(call, track, time.perf_counter() + (at - time.time()), mid=lambda n=s['name']: capture(shots, f'{carry}-{n}-mid'))
            played.append({'k': k, 'name': s['name'], 'held_before': held, **r})
            say(f'{label} {s["name"]}: {r}, {held}')
        # The recorder stops itself at 2 minutes: the next start waits for it (a stop before would cut the file).
        time.sleep(max(0.0, start + RECORDING_S + 1.5 - time.time()))
        return {'label': label, 'carry': carry, 'file': rec.name, 'played': played, 'held_end': held_now(since)}

    for carry in CARRIES:
        for half, ks in (('slow', list(range(0, 14, 2))), ('fast', list(range(1, 14, 2)))):
            r = recording(carry, ks, f'{carry}/{half}')
            if r:
                looks = looks_per_slot(logs / 'calibration' / r['file'])
                r['looks'] = {SLOTS[k]: looks[k] for k in ks}
                report['recordings'].append(r)
                (out / 'held-turn.json').write_text(json.dumps(report, indent=2, default=str), encoding='utf-8')
    # One repeat of each motion that took no look, carries in order, while the budget lasts.
    for carry in CARRIES:
        blind = sorted({SLOTS.index(n) for r in report['recordings'] if r['carry'] == carry for n, v in r['looks'].items() if v == 0})
        if blind and time.monotonic() - began < a.budget_s:
            r = recording(carry, blind, f'{carry}/repeat')
            if r:
                looks = looks_per_slot(logs / 'calibration' / r['file'])
                r['looks'] = {SLOTS[k]: looks[k] for k in blind}
                report['repeats'].append(r)
    (out / 'held-turn.json').write_text(json.dumps(report, indent=2, default=str), encoding='utf-8')
    say('done; calls retried', call.retried)
    return 0


def opening(a):
    """One opening, the camera released first: frames from the press on (probe.exe, as fast as it goes, for `--burst-s`), then
    the right grip takes it again at the opening place. `--no-marks`: the marks not read (orbit-vr-tune.json camera_use_window)."""
    import preflight as p
    import standin_paths
    out = Path(a.out) / 'shots'
    logs = Path(a.logs)
    call = Fast()
    tune = standin_paths.app_local(OWNER) / 'orbit-vr-tune.json'
    saved = tune.read_text(encoding='utf-8') if tune.is_file() else None
    try:
        if a.no_marks:
            t = json.loads(saved) if saved else {}
            t['camera_use_window'] = True
            tune.write_text(json.dumps(t), encoding='utf-8')
            time.sleep(1.0)
        call(action='input', device='right', input='grip', value=0.0, duration_s=0)
        time.sleep(0.4)
        call(action='camera_mode', mode=0)
        time.sleep(1.5)
        tail = p.LogTail(logs)
        for dev, pos in (('head', p.HEAD), ('left', p.LEFT), ('right', p.CAMERA_RIGHT)):
            call(action='pose', device=dev, position=list(pos), rotation=list(p.pitch_q(-35)) if dev == 'head' else [1, 0, 0, 0], duration_s=0.3)
        # Awake: the headset reads "taken off" 20 s after its pose last changed, and the overlay is paused then (the 06:47
        # opening was pressed while paused and seen only when the take moved the hand).
        for k in range(6):
            call(action='pose', device='head', position=list(p.HEAD), rotation=list(p.pitch_q(-33 if k % 2 else -37)), duration_s=0)
            time.sleep(0.3)
        call(action='pose', device='head', position=list(p.HEAD), rotation=list(p.pitch_q(-35)), duration_s=0)
        time.sleep(0.5)
        tail.mark()
        frames = []
        stop = threading.Event()
        def burst():
            n = 0
            while not stop.is_set():
                jpg, t = capture(out, f'{a.name}-{n:02d}')
                if jpg:
                    frames.append((jpg.name, round(t, 3)))
                n += 1
        pressed = time.time()
        th = threading.Thread(target=burst, daemon=True)
        th.start()
        call(action='camera', device='right')
        line = p.wait_for(tail, 'camera reckon: opened', 6)
        time.sleep(max(0.0, a.burst_s - (time.time() - pressed)))
        stop.set()
        th.join(timeout=25)
        time.sleep(1.0)
        held = take_right(call, logs)
        after = [l for l in log_lines(logs, utc(pressed - 1)) if 'camera re' in l and ('opened' in l or 'tools show' in l or 'put back' in l or 'kept for the next' in l or 'corrected by' in l)]
        result = {'name': a.name, 'pressed_unix': pressed, 'opened': (line or '')[:200], 'frames': frames, 'log': after[:12], 'held': held}
        (Path(a.out) / f'opening-{a.name}.json').write_text(json.dumps(result, indent=2), encoding='utf-8')
        print(json.dumps({k: v for k, v in result.items() if k != 'frames'}, indent=1), f'{len(frames)} frames')
    finally:
        if a.no_marks:
            if saved is None:
                tune.unlink(missing_ok=True)
            else:
                tune.write_text(saved, encoding='utf-8')
    return 0


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ask.add_subparsers(dest='cmd', required=True)
    d = sub.add_parser('dry', help='no VR: the plan, the written speed, the menu and held checks on saved frames')
    d.add_argument('--kf', required=True)
    d.add_argument('--shots', required=True)
    d.add_argument('--log', help='a saved vr-test.log')
    t = sub.add_parser('turn', help='inside a granted turn: the three carries, two recordings each')
    t.add_argument('--kf', required=True)
    t.add_argument('--exe', required=True)
    t.add_argument('--logs', required=True)
    t.add_argument('--out', required=True)
    t.add_argument('--budget-s', type=float, default=17 * 60)
    t.add_argument('--right-at', type=float, nargs=3, default=[0.22, 1.25, -0.33])
    o = sub.add_parser('opening', help='inside a granted turn: one opening filmed')
    o.add_argument('--logs', required=True)
    o.add_argument('--out', required=True)
    o.add_argument('--name', required=True)
    o.add_argument('--no-marks', action='store_true')
    o.add_argument('--burst-s', type=float, default=3.0)
    a = ask.parse_args()
    return {'dry': dry, 'turn': run, 'opening': opening}[a.cmd](a)


if __name__ == '__main__':
    sys.exit(main())
