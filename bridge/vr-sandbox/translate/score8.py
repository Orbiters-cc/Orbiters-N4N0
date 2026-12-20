"""Batch 1227 round 8: each build's shown world heading (its own live recording's `shown`) against VRChat's, read from the
filmed board (template-matched pens/Info block of the motion's first frame), per filmed frame.

    python score8.py <turn folder> [main,fixes,rest]

The turn folder holds motions-<label>.json (translate_turn.py motions), film/<label>-<motion>-motion.jsonl and each build's
logs in <label>/ (translation-record-*.jsonl, translate.log). Each motion's recording is the one the driver named; its clock is
aligned to the motion by the recorded sticks and head against the motion's own schedule (translate_turn.at), 5 ms steps.
Turns: error = ours - VRChat. Orbits, the approach and the walk: VRChat's world does not turn, error = ours' own turn."""
import json, math, sys
from pathlib import Path
import numpy as np, cv2

HERE = Path(__file__).resolve().parent
sys.path.insert(0, r'C:/Users/Enzo/.orbiters-build/night-1119/batch-1227/harness/translate')
sys.path.insert(0, r'C:/Users/Enzo/.orbiters-build/night-1119/batch-1227/harness/camera-held')
sys.path.insert(0, r'C:/Users/Enzo/.orbiters-build/night-1119/batch-1227/harness/sandbox-preflight')
import translate_turn as tt  # noqa: E402

T = Path(sys.argv[1]); LABELS = sys.argv[2].split(',') if len(sys.argv) > 2 else ['main', 'fixes', 'rest']
K = -6.28  # film px a degree of the shown heading (round 5's fit on slow turns); refit below and printed
SIGN = -1.0
TURNING = {'turn90-slow', 'turn90-fast', 'turn180-slow', 'turn180-fast', 'snap', 'silence'}


def heading(m): return math.degrees(math.atan2(m[0][2], m[2][2]))
def unwrap(a): return np.degrees(np.unwrap(np.radians(a)))


def load_rec(p):
    turns, shown, osc, mapped = [], [], [], []
    for l in open(p):
        try: r = json.loads(l)
        except Exception: continue
        k = r.get('k')
        if k == 'turn': turns.append((r['t'], r['turn'], r['walk'][0], r['walk'][1], r['head'][0][3], r['head'][2][3]))
        elif k == 'shown': shown.append((r['t'], heading(r['display'])))
        elif k == 'mapped': mapped.append((r['t'], heading(r['to_tracking'])))
        elif k == 'osc' and r['n'].startswith('N4N0/World'): osc.append(r['t'])
    # builds without the `shown` record (all of round 9's): the world estimate drawn from, `mapped`
    s = np.array(shown if shown else mapped); s[:, 1] = unwrap(s[:, 1])
    return np.array(turns), s, np.array(osc)


def board(paths):
    g = [cv2.imread(p, 0) for p in paths]
    h, w = g[0].shape
    x0, y0, x1, y1 = int(.66 * w), int(.36 * h), int(.86 * w), int(.46 * h)
    tpl = g[0][y0:y1, x0:x1]
    bx, sc = [], []
    for im in g:
        r = cv2.matchTemplate(im, tpl, cv2.TM_CCOEFF_NORMED)
        _, mx, _, loc = cv2.minMaxLoc(r)
        bx.append(loc[0] - x0); sc.append(mx)
    return np.array(bx, float), np.array(sc), w, x0, x1 - x0


def align(m, turns):
    """The recording time of the motion's start: the recorded sticks and head against the schedule."""
    L = tt.length(m)
    u = np.arange(0.0, L, 0.02)
    sched = np.array([[a[0], a[1][0], a[1][1], a[2][0], a[2][2]] for a in (tt.at(m, x) for x in u)])
    head0 = turns[:, 4:6]
    best = None
    for t0 in np.arange(turns[0, 0], turns[-1, 0] - L, 0.005):
        idx = np.searchsorted(turns[:, 0], t0 + u).clip(0, len(turns) - 1)
        rec = turns[idx]
        # head offsets relative to the recording at the motion's start
        hx, hz = rec[:, 4] - rec[0, 4], rec[:, 5] - rec[0, 5]
        e = (np.abs(rec[:, 1] - sched[:, 0]).mean() + np.abs(rec[:, 2] - sched[:, 1]).mean() + np.abs(rec[:, 3] - sched[:, 2]).mean()
             + np.abs(hx - sched[:, 3]).mean() + np.abs(hz - sched[:, 4]).mean())
        if best is None or e < best[0]:
            best = (e, t0)
    return best[1], best[0]


rows = []
for label in LABELS:
    ms = json.load(open(T / f'motions-{label}.json'))
    cache = {}
    for m in ms:
        if 'skipped' in m:
            rows.append(dict(label=label, motion=m['name'], skipped=m['skipped'])); continue
        name = m['name']
        mdef = next(x for x in tt.motions() if x['name'] == name)
        # the recording holding the motion: every recording of the build tried, the best schedule fit kept (round 9: the
        # driver could not always tell which one was under way; a motion may also run past a recording's end)
        best = None
        for rp in sorted((T / label).glob('translation-record-*.jsonl')):
            if rp.name not in cache:
                cache[rp.name] = load_rec(rp)
            tr = cache[rp.name][0]
            if len(tr) < 10 or tr[-1, 0] - tr[0, 0] < tt.length(mdef):
                continue
            t0c, fitc = align(mdef, tr)
            if best is None or fitc < best[0]:
                best = (fitc, t0c, rp.name)
        if best is None:
            rows.append(dict(label=label, motion=name, skipped='no recording')); continue
        fit, t0, recname = best
        turns, shown, osc = cache[recname]
        fr = [json.loads(l) for l in open(T / 'film' / f'{label}-{name}-motion.jsonl')]
        fr = [r for r in fr if r.get('eye', 0) == 0]
        # film-probe dates frames on QPC; Python's perf_counter is QPC on Windows (the driver records the difference)
        ft = np.array([r['before_qpc'] for r in fr]) - (m['start_pc'] + m.get('qpc_minus_perf', 0.0))
        bx, sc, fw, tx0, tw = board([r['path'] for r in fr])
        segs = mdef['segments']
        ends = np.cumsum([s[0] for s in segs]); starts = np.r_[0, ends[:-1]]
        turning = name in TURNING
        pushing = lambda u: any(a <= u < b for a, b, s in zip(starts, ends, segs) if s[1] != 0.0)
        last_end = max((b for b, s in zip(ends, segs) if s[1] != 0.0), default=None)
        vrc = bx / K if turning else np.zeros_like(bx)
        ours = np.interp(ft + t0, shown[:, 0], shown[:, 1]); ours = ours - np.interp(t0 + ft[0], shown[:, 0], shown[:, 1])
        # Round 10: a frame counts only when the board is in it. Where the drawn heading puts the block (it is within ~20 deg of
        # VRChat's on every build) must be inside the picture with the block's width to spare, and the match must be near it: a
        # match far from there is a false spot (round 9's 140 deg maxima), not the board.
        expect = tx0 + ours * K
        inside = (expect > 0.5 * tw) & (expect < fw - 1.5 * tw)
        near = np.abs(bx - ours * K) < 20.0 * abs(K)
        ok = (sc > 0.75) & (inside | ~np.array([name in TURNING] * len(sc))) & near
        e = ours - vrc
        mid = [abs(x) for x, u, k in zip(e, ft, ok) if k and pushing(u)]
        if last_end is not None and turning:
            after = [(u, x) for x, u, k in zip(e, ft, ok) if k and u > last_end]
            first = abs(after[0][1]) if after else float('nan'); first_t = after[0][0] - last_end if after else float('nan')
            rest = max((abs(x) for u, x in after if u > last_end + 0.3), default=float('nan'))
        else:
            first = first_t = float('nan'); rest = max((abs(x) for x, k in zip(e, ok) if k), default=float('nan'))
        # what the eye sees of the build itself: steps backward against a push, and the largest frame-to-frame step at rest
        sel = (shown[:, 0] >= t0) & (shown[:, 0] <= t0 + tt.length(mdef) + 0.5)
        ts, hh = shown[sel, 0], shown[sel, 1]
        inc = np.diff(hh); tm = ts[1:]
        st = np.interp(tm, turns[:, 0], turns[:, 1])
        pushed_t = turns[np.abs(turns[:, 1]) > 0.3, 0]
        since = np.array([x - pushed_t[pushed_t <= x].max() if (pushed_t <= x).any() else 99 for x in tm])
        bk = -(inc * np.sign(st) * SIGN)
        rev = int(((np.abs(st) > 0.5) & (bk > 0.05)).sum())
        backmax = float(bk[np.abs(st) > 0.5].max()) if (np.abs(st) > 0.5).any() else 0.0
        rest_moves = np.abs(inc[(np.abs(st) < 0.1) & (since > 0.15) & (since < 1.5)])
        step = float(rest_moves.max()) if len(rest_moves) else 0.0
        turn_moves = np.abs(inc[np.abs(st) > 0.5])
        turnstep = float(turn_moves.max()) if len(turn_moves) else 0.0
        # the anchor's readings: the longest quiet gap inside the motion
        o = osc[(osc >= t0) & (osc <= t0 + tt.length(mdef))]
        quiet = float(np.diff(np.r_[t0, o, t0 + tt.length(mdef)]).max())
        lost = sum('registration was lost' in l for l in m.get('log', []))
        rows.append(dict(label=label, motion=name, rec=recname, fit=fit, first=first, first_t=first_t, rest=rest,
                         mid=max(mid, default=float('nan')), mid_mean=float(np.mean(mid)) if mid else float('nan'), step=step,
                         turnstep=turnstep, rev=rev, backmax=backmax, quiet=quiet, lost=lost, seen=int(ok.sum()), frames_n=len(ok),
                         frames=' '.join(f'{x:+.1f}' if k else '.' for x, k in zip(e, ok)), film_t=list(map(float, ft)), vrc=list(map(float, vrc)),
                         ours=list(map(float, ours)), score=list(map(float, sc)), ok=list(map(bool, ok))))

# K check: least squares over the slow turns' seen frames of every build (ours against the film)
xs, ys = [], []
for r in rows:
    if 'slow' in r['motion'] and 'ours' in r:
        ok = np.array(r['ok'])
        xs += list(np.array(r['ours'])[ok]); ys += list((np.array(r['vrc']) * K)[ok])
if xs:
    xs, ys = np.array(xs), np.array(ys)
    print(f'film px a degree, fit on slow turns: {float(np.dot(xs, ys) / np.dot(xs, xs)):.2f} (used {K})')
f = lambda x: '   - ' if x is None or (isinstance(x, float) and math.isnan(x)) else f'{x:5.2f}'
for r in rows:
    if 'skipped' in r:
        print(f"{r['label']:6} {r['motion']:13} SKIPPED {r['skipped']}"); continue
    print(f"{r['label']:6} {r['motion']:13} fit {r['fit']:.3f} seen {r['seen']}/{r['frames_n']}  first {f(r['first'])} (+{r['first_t']:.2f} s)  0.3s+ {f(r['rest'])}  mid mean {f(r['mid_mean'])} max {f(r['mid'])}  rest step {r['step']:.3f}  turn step {r['turnstep']:.2f}  back {r['rev']} ({r['backmax']:.2f})  quiet {r['quiet']:.2f} s  lost {r['lost']}")
json.dump(rows, open(T / 'score8.json', 'w'), indent=0)
