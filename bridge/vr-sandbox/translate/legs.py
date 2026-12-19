import json, math, sys, numpy as np
from pathlib import Path
T = Path(sys.argv[1])
def heading(m): return math.degrees(math.atan2(m[0][2], m[2][2]))
def load(p):
    turn, shown, mapped, lag = [], [], [], []
    for l in open(p):
        try: r = json.loads(l)
        except Exception: continue
        k = r.get('k')
        if k == 'turn': turn.append((r['t'], r['turn']))
        elif k == 'shown': shown.append((r['t'], heading(r['display']))); lag.append((r['t'], r['lag'] if r['lag'] is not None else np.nan))
        elif k == 'mapped': mapped.append((r['t'], heading(r['to_tracking'])))
    f = lambda a: np.array(a)
    turn, shown, mapped, lag = f(turn), f(shown), f(mapped), f(lag)
    shown[:, 1] = np.degrees(np.unwrap(np.radians(shown[:, 1]))); mapped[:, 1] = np.degrees(np.unwrap(np.radians(mapped[:, 1])))
    return turn, shown, mapped, lag
for label, rec in (('new', '11-07-52'), ('before', '11-11-36')):
    turn, shown, mapped, lag = load(next(T.glob(f'translation-record-*{rec}*.jsonl')))
    # pushes: runs of |stick| > 0.3
    on = np.abs(turn[:, 1]) > 0.3
    edges = np.flatnonzero(np.diff(on.astype(int)))
    runs = [(turn[a + 1, 0], turn[b + 1, 0], turn[a + 1, 1]) for a, b in zip(edges[::2], edges[1::2])]
    print(label)
    for s, e, v in runs:
        if e - s < 0.3: continue
        hs = lambda arr, t: np.interp(t, arr[:, 0], arr[:, 1])
        dt = np.diff(turn[(turn[:, 0] >= s - 0.05) & (turn[:, 0] <= e + 0.05), 0])
        L = lag[(lag[:, 0] >= s) & (lag[:, 0] <= e + 0.3), 1]
        print(f'  push {v:+.2f} {s:7.2f}-{e:7.2f} ({e - s:.2f} s): shown {hs(shown, e + 0.4) - hs(shown, s - 0.05):+7.2f}  mapped {hs(mapped, e + 0.4) - hs(mapped, s - 0.05):+7.2f}  turn gaps max {1000 * dt.max():.0f} ms  lag ms median {1000 * np.nanmedian(L) if len(L) else float("nan"):.0f} max {1000 * np.nanmax(L) if np.isfinite(L).any() else float("nan"):.0f}')
