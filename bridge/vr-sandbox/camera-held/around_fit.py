"""Does the film offset follow the hand's motion over VRChat's frame age?

The explanation under test (2026-12-21): VRChat draws its camera panel from the hand and head poses of its frame; when that
frame is shown again (the compositor reprojects it for head rotation only) the panel stays where the hand was, while our
tools, composited by SteamVR, follow the newest poses. The gap on screen is then the angle between where the hand was seen
from the head when VRChat's frame was made and where it is now:

    predicted = angle(hand(t - age) - head(t - age), hand(t) - head(t))      (world orientation; head rotation is reprojected)

Per film frame: the film offset (film_offsets.frame_offset, mrad), the frame age at that moment from the app's recorder (a
compositor frame showing VRChat's frame for the k-th time: age (k - 1) / display Hz), and the hand and head poses from the
keyframes the sandbox played (exact for the sandbox). In mm at the hand: mrad x the hand's distance from the head (m).
Fit per build: offset_mm = a + b * predicted_mm (b near 1 and a small: the explanation holds; b near 0: it does not).

    python around_fit.py --turn <turn> --kf <keyframes> [--labels main20,clock20] [--png fit.png]
    python around_fit.py self-test
"""
import argparse
import json
import math
import statistics
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))


def unit(v):
    n = math.sqrt(sum(x * x for x in v)) or 1.0
    return [x / n for x in v]


def angle(a, b):
    a, b = unit(a), unit(b)
    return math.acos(max(-1.0, min(1.0, sum(x * y for x, y in zip(a, b)))))


def predicted(track, t, age):
    """(predicted gap in rad, hand distance in m, hand speed across the view in m/s) at motion time t for a frame `age` old."""
    now = track.at(max(0.0, t))
    old = track.at(max(0.0, t - age))
    rel_now = [h - e for h, e in zip(now['right'][0], now['head'][0])]
    rel_old = [h - e for h, e in zip(old['right'][0], old['head'][0])]
    dist = math.sqrt(sum(x * x for x in rel_now))
    # Across the view: the relative velocity without its part along the line of sight (25 ms difference).
    a, b = track.at(max(0.0, t - 0.025)), track.at(t + 0.025)
    va = [(hb - ha) / 0.05 - (eb - ea) / 0.05 for ha, hb, ea, eb in zip(a['right'][0], b['right'][0], a['head'][0], b['head'][0])]
    u = unit(rel_now)
    along = sum(x * y for x, y in zip(va, u))
    across = math.sqrt(max(0.0, sum(x * x for x in va) - along * along))
    return angle(rel_old, rel_now), dist, across


def frame_ages(jsonl):
    """[(unix s, age s)]: how old the pose of VRChat's frame on screen is, through the recording.

    From the app's own 'a' records when it writes them (frame-clock2: its clock's reading on each held turn). Otherwise rebuilt
    from the compositor's 'f' records the way frame-clock2 reads them (2026-12-21): one record per VRChat frame, seen from the vsync
    it went up on; its poses read at `st + npr` (put on our clock by the 10th percentile of `seen vsync - (st + nfr)`, less 2 ms),
    predicted for a running start (3 ms), a vsync and the vsync-to-photons later; on screen until the next record is seen. The age at
    a moment is then the moment plus the vsync-to-photons less that pose time.
    """
    rows = [json.loads(l) for l in Path(jsonl).read_text(encoding='utf-8').splitlines() if l.strip()]
    h = next(r for r in rows if r['k'] == 'h')
    base = h['unix_ms'] / 1000.0 - h['t'] / 1e9
    own = [(base + r['t'] / 1e9, r['age'] / 1000.0) for r in rows if r['k'] == 'a' and r.get('age') is not None]
    if own:
        return own
    hz = h.get('hz') or 72
    period = 1.0 / hz
    photons = (h.get('v2p') or 0.0) / 1000.0
    first = {}
    for r in rows:
        if r['k'] == 'f' and r.get('st') and r.get('npr') is not None and r.get('nfr') is not None:
            first.setdefault(r['i'], r)
    fr = sorted(first.values(), key=lambda r: r['t'])
    if len(fr) < 20:
        return []
    links = sorted((r['t'] / 1e9 - r['sv']) - (r['st'] + r['nfr'] / 1000.0) for r in fr)
    link = links[len(links) // 10] - 0.002
    out = []
    for r, nxt in zip(fr, fr[1:] + [None]):
        pose = r['st'] + r['npr'] / 1000.0 + link + 0.003 + period + photons
        seen = r['t'] / 1e9
        until = nxt['t'] / 1e9 if nxt else seen + period
        t = seen
        while t < until:
            out.append((base + t, max(0.0, t + photons - pose)))
            t += period
    return out


def age_at(ages, times, t):
    import bisect
    i = bisect.bisect_right(times, t) - 1
    if i < 0 or t - ages[i][0] > 0.05:
        return None
    return ages[i][1]


def fit(xs, ys):
    n = len(xs)
    if n < 3:
        return None
    mx, my = statistics.fmean(xs), statistics.fmean(ys)
    sxx = sum((x - mx) ** 2 for x in xs)
    if sxx == 0:
        return {'n': n, 'slope': None, 'intercept': round(my, 2), 'r2': None}
    b = sum((x - mx) * (y - my) for x, y in zip(xs, ys)) / sxx
    a = my - b * mx
    ss = sum((y - my) ** 2 for y in ys) or 1e-12
    r2 = 1 - sum((y - a - b * x) ** 2 for x, y in zip(xs, ys)) / ss
    return {'n': n, 'slope': round(b, 3), 'intercept': round(a, 2), 'r2': round(r2, 3)}


def collect(turn, kf, labels):
    import cv2
    import film_offsets as fo
    import held_turn as ht
    rep = json.loads((turn / 'held-film.json').read_text(encoding='utf-8'))
    pts = []
    for r in rep['runs']:
        if r.get('label') not in labels or 'file' not in r:
            continue
        rec = turn / f"{r['label']}-{r['half']}" / r['file']
        if not rec.is_file():
            continue
        ages = frame_ages(rec)
        times = [a[0] for a in ages]
        for p in r['played']:
            if not p.get('frames'):
                continue
            track = ht.Track(Path(kf) / f"{ht.SLOTS[p['k']]}.json")
            at = r['start_unix'] + ht.READY_S + ht.SLOT_S * p['k']
            for t, path in p['frames']:
                if t < 0 or t > track.duration:
                    continue
                im = cv2.imread(str(path))
                if im is None:
                    continue
                mrad, n, nf, ns = fo.frame_offset(im)
                if mrad is None or mrad == math.inf:
                    continue
                age = age_at(ages, times, at + t)
                if age is None:
                    continue
                gap, dist, across = predicted(track, t, age)
                pts.append({'label': r['label'], 'motion': p['name'], 't': t, 'age_ms': round(age * 1000, 1), 'offset_mrad': round(mrad, 2),
                            'offset_mm': round(mrad * dist, 2), 'predicted_mm': round(gap * 1000 * dist, 2),
                            'speed_age_mm': round(across * age * 1000, 2), 'hand_speed': round(across, 3), 'dist_m': round(dist, 3)})
    return pts


def report(pts, labels, png=None):
    out = {}
    for l in labels:
        p = [x for x in pts if x['label'] == l]
        out[l] = {'fit_predicted': fit([x['predicted_mm'] for x in p], [x['offset_mm'] for x in p]),
                  'fit_speed_age': fit([x['speed_age_mm'] for x in p], [x['offset_mm'] for x in p])}
        bins = {}
        for x in p:
            b = min(int(x['predicted_mm'] // 2) * 2, 20)
            bins.setdefault(b, []).append(x['offset_mm'])
        out[l]['bins'] = {f'{b}-{b + 2} mm': (len(v), round(statistics.median(v), 2)) for b, v in sorted(bins.items())}
        ages = [x['age_ms'] for x in p]
        out[l]['age_ms_p50_p90'] = (statistics.median(ages), sorted(ages)[int(0.9 * (len(ages) - 1))]) if ages else None
    if png and pts:
        plot(pts, labels, out, png)
    return out


def plot(pts, labels, out, png):
    """Scatter per build (OpenCV: this Python's matplotlib cannot load PIL): x the predicted gap, y the film offset, both mm at the
    hand; dashed grey the line offset = prediction, red the fit."""
    import cv2
    import numpy as np
    W, H, M = 520, 480, 50
    lim = max(2.0, min(40.0, max(max(x['predicted_mm'], x['offset_mm']) for x in pts)))
    panels = []
    for l in labels:
        im = np.full((H, W, 3), 255, np.uint8)
        X = lambda v: int(M + (W - M - 10) * min(v, lim) / lim)
        Y = lambda v: int(H - M - (H - M - 30) * min(v, lim) / lim)
        cv2.rectangle(im, (M, 30), (W - 10, H - M), (0, 0, 0), 1)
        for k in range(0, int(lim) + 1, max(1, int(lim // 5))):
            cv2.putText(im, str(k), (X(k) - 5, H - M + 18), cv2.FONT_HERSHEY_SIMPLEX, 0.4, (0, 0, 0), 1)
            cv2.putText(im, str(k), (M - 30, Y(k) + 4), cv2.FONT_HERSHEY_SIMPLEX, 0.4, (0, 0, 0), 1)
        cv2.line(im, (X(0), Y(0)), (X(lim), Y(lim)), (150, 150, 150), 1, cv2.LINE_AA)
        for x in pts:
            if x['label'] == l:
                cv2.circle(im, (X(x['predicted_mm']), Y(x['offset_mm'])), 2, (200, 120, 40), -1, cv2.LINE_AA)
        f = out[l]['fit_predicted']
        if f and f['slope'] is not None:
            cv2.line(im, (X(0), Y(max(0, f['intercept']))), (X(lim), Y(max(0, f['intercept'] + f['slope'] * lim))), (0, 0, 220), 2, cv2.LINE_AA)
            cv2.putText(im, f"{l}: offset = {f['slope']} x pred + {f['intercept']} mm, r2 {f['r2']}, n {f['n']}", (M, 20),
                        cv2.FONT_HERSHEY_SIMPLEX, 0.42, (0, 0, 0), 1, cv2.LINE_AA)
        cv2.putText(im, 'hand moved over VRChat frame age (mm at the hand)', (M, H - 12), cv2.FONT_HERSHEY_SIMPLEX, 0.42, (0, 0, 0), 1, cv2.LINE_AA)
        cv2.putText(im, 'film offset (mm at the hand)', (5, 45), cv2.FONT_HERSHEY_SIMPLEX, 0.42, (0, 0, 0), 1, cv2.LINE_AA)
        panels.append(im)
    cv2.imwrite(str(png), np.hstack(panels))


def self_test():
    import held_turn as ht
    ok = True
    # A hand moving 0.3 m/s across the view at 0.5 m, a 50 ms old frame: 15 mm, 30 mrad.
    class T:
        duration = 8.0

        def at(self, t):
            return {'head': ([0, 1.6, 0], [1, 0, 0, 0]), 'right': ([0.3 * t, 1.6, -0.5], [1, 0, 0, 0])}
    gap, dist, across = predicted(T(), 0.05, 0.05)
    ok &= abs(gap * 1000 * dist - 15.0) < 0.6 and abs(across - 0.3) < 0.01
    f = fit([0, 1, 2, 3, 4], [0.5, 1.5, 2.5, 3.5, 4.5])
    ok &= f['slope'] == 1.0 and f['intercept'] == 0.5 and f['r2'] == 1.0
    print('around_fit self-test', 'PASSED' if ok else 'FAILED', round(gap * 1000 * dist, 2), round(across, 3))
    return 0 if ok else 1


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('cmd', nargs='?', default='run')
    ap.add_argument('--turn')
    ap.add_argument('--kf')
    ap.add_argument('--labels', default='main20,clock20')
    ap.add_argument('--png')
    a = ap.parse_args()
    if a.cmd == 'self-test':
        return self_test()
    turn = Path(a.turn)
    labels = a.labels.split(',')
    pts = collect(turn, a.kf, labels)
    (turn / 'around-fit-points.json').write_text(json.dumps(pts), encoding='utf-8')
    out = report(pts, labels, a.png)
    (turn / 'around-fit.json').write_text(json.dumps(out, indent=1), encoding='utf-8')
    for l, v in out.items():
        print(l, json.dumps(v))
    return 0


if __name__ == '__main__':
    sys.exit(main())
