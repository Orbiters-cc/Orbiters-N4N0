"""Batch 1227 round 5: the board's filmed position as the truth. VRChat's yaw from the film (phase correlation frame to frame,
and the net from the before/after frames), the overlay's from its recorded `shown` display, aligned on the turning stick."""
import json, math, sys, glob
from pathlib import Path
import numpy as np, cv2

T = Path(sys.argv[1])
REC = sorted(T.glob('translation-record-*.jsonl'))

def heading(m):  # yaw of a 3x4 (rotation about +Y), degrees
    return math.degrees(math.atan2(m[0][2], m[2][2]))

def load(p):
    turns, shown = [], []
    for l in open(p):
        try: r = json.loads(l)
        except Exception: continue
        if r.get('k') == 'turn': turns.append((r['t'], r['turn']))
        elif r.get('k') == 'shown': shown.append((r['t'], heading(r['display'])))
    return np.array(turns), np.array(shown)

def onsets(turns):
    out, rest = [], 0.0
    for t, v in turns:
        if abs(v) > 0.3 and rest > 0.4: out.append((t, v))
        rest = rest + 0.0 if abs(v) > 0.3 else rest
        if abs(v) > 0.3: rest = 0.0
        else: rest += 0.0
    # simpler: an onset is a push after >= 0.4 s of rest
    out, last_push = [], -9
    for t, v in turns:
        if abs(v) > 0.3:
            if t - last_push > 0.4: out.append((t, v))
            last_push = t
    return out

def unwrap(a):
    return np.degrees(np.unwrap(np.radians(a)))

def gray(p):
    im = cv2.imread(p, 0).astype(np.float32)
    h, w = im.shape
    return im[int(.15*h):int(.75*h)]

def shift(a, b):
    win = cv2.createHanningWindow(a.shape[::-1], cv2.CV_32F)
    (dx, dy), resp = cv2.phaseCorrelate(a, b, win)
    return dx, resp

def segments(name):
    each = {'turn90-slow': (0.63, 1.5), 'turn90-fast': (1.0, 0.45), 'turn180-slow': (0.63, 3.0), 'turn180-fast': (1.0, 0.9)}
    if name in each:
        push, e = each[name]
        return [(0.6, 0.0), (e, push), (0.8, 0.0), (e, -push), (1.2, 0.0)]
    segs = [(0.6, 0.0)]
    for v in (0.95, 0.95, 0.95, -0.95, -0.95, -0.95):
        segs += [(0.15, v), (0.6, 0.0)]
    return segs + [(0.8, 0.0)]

recs = [(p, *load(p)) for p in REC]
out = {}
for label in ('new', 'before'):
    ms = json.load(open(T / f'motions-{label}.json'))
    for m in ms:
        name, S = m['name'], m['start_pc']
        if not name.startswith(('turn', 'snap')): continue
        # film
        fr = [json.loads(l) for l in open(T / 'film' / f'{label}-{name}-motion.jsonl')]
        ft = np.array([r['before_qpc'] - S for r in fr]); paths = [r['path'] for r in fr]
        g = [cv2.imread(p, 0) for p in paths]
        h, w = g[0].shape
        # the board's pens and Info block in the first (rest) frame: no translated text in it
        g0 = g[0]
        x0, y0, x1, y1 = int(.66 * w), int(.36 * h), int(.86 * w), int(.46 * h)
        tpl = g0[y0:y1, x0:x1]
        bx, score = [], []
        for im in g:
            r = cv2.matchTemplate(im, tpl, cv2.TM_CCOEFF_NORMED)
            _, mx, _, loc = cv2.minMaxLoc(r)
            bx.append(loc[0] - x0); score.append(mx)
        film = np.array(bx, float); score = np.array(score)
        net_px, resp = film[-1], score[-1]
        # the recording holding this motion: onset 0.6 s in
        best = None
        for p, turns, shown in [r for r in recs if ('11-07-52' in str(r[0])) == (label == 'new')]:
            for t, v in onsets(turns):
                off = (S + 0.6) - t  # qpc = t + off ... in motion seconds: t_rec + off - S
                # all onsets of this motion must line up
                best = best or None
                cand = (p, off, turns, shown)
                # check the motion's push sign
                first_push = next(s[1] for s in segments(name) if s[1] != 0.0)
                if np.sign(v) != np.sign(first_push): continue
                # score: stick in recording during the motion matches the schedule
                tt = turns[(turns[:, 0] > t - 0.6) & (turns[:, 0] < t - 0.6 + sum(s[0] for s in segments(name)))]
                if len(tt) < 50: continue
                sched = []
                for tr, vr in tt:
                    u = tr - (t - 0.6); s0 = 0; val = 0.0
                    for dur, push in segments(name):
                        if u < s0 + dur: val = push; break
                        s0 += dur
                    sched.append(val)
                err = np.mean(np.abs(np.array(sched) - tt[:, 1]))
                if best is None or err < best[0]: best = (err, cand, t)
        err, (p, off, turns, shown), t_on = best
        t0 = t_on - 0.6  # recording time of the motion's start
        su = shown.copy(); su[:, 1] = unwrap(su[:, 1])
        ours = np.interp(ft + t0, su[:, 0], su[:, 1])
        ours -= ours[0]
        out[(label, name)] = dict(score=score, ft=ft, film=film, ours=ours, net_px=net_px, resp=resp, fit=err, rec=Path(p).name)

# px per degree and sign: least squares over every slow turn frame (both models), film against ours
xs, ys = [], []
for (label, name), d in out.items():
    if 'slow' in name:
        ok = d['score'] > 0.75
        xs += list(d['ours'][ok]); ys += list(d['film'][ok])
xs, ys = np.array(xs), np.array(ys)
k = float(np.dot(xs, ys) / np.dot(xs, xs))
print(f'film px per degree of shown heading: {k:.2f} (fit on slow turns)')
for (label, name), d in sorted(out.items(), key=lambda x: (x[0][1], x[0][0])):
    vr = d['film'] / k
    e = d['ours'] - vr
    print(f"\n{label:6} {name:13} rec {d['rec'][19:38]} stick fit {d['fit']:.3f}; net: VRChat {d['net_px']/k:+.2f} deg (before->after frames, resp {d['resp']:.2f}), ours {d['ours'][-1]:+.2f}, film sum {vr[-1]:+.2f}")
    print('   t   ' + ' '.join(f'{t:5.2f}' for t in d['ft'][::2]))
    print('  vrc  ' + ' '.join(f'{v:5.0f}' for v in vr[::2]))
    print('  err  ' + ' '.join((f'{v:5.1f}' if sc > 0.75 else '    .') for v, sc in zip(e[::2], d['score'][::2])))
np.save(Path(__file__).parent / 'film-truth.npy', {f'{a}|{b}': v for (a, b), v in out.items()}, allow_pickle=True)
