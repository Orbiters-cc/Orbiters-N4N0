"""Film-true offset between VRChat's camera panel and our camera tools, from the film frames alone (no look records, no app state).

Our four calibration fiducials (green disc in a magenta ring, rigid on our copy of the panel at camera_reposition::MARKERS) give the
homography from the panel's units to the frame; through it, where N4N0's five marks on VRChat's picture (contracts marks::CENTRES,
magenta discs) would be if our tools sat exactly on VRChat's panel. The offset of a frame is the median distance from those places to
the magenta discs found near them (3 of 5 at least), as an angle at the eye (mrad). While the app is paused the fiducials stay where
the tools last were, so a frame still says whether the tools sit on the panel.

    python film_offsets.py table --turn <turn folder> [--labels main,solve,clock]
    python film_offsets.py debug --frame <jpg> --out <png>
    python film_offsets.py self-test
"""
import argparse
import itertools
import json
import math
import statistics
import sys
from pathlib import Path

import cv2
import numpy as np

# camera_reposition::MARKERS (panel units), marks::CENTRES with PICTURE_UNITS 410 x 410/1.793.
FIDUCIALS = np.float32([[-232.0, -142.0], [232.0, -142.0], [232.0, 142.0], [-232.0, 142.0]])
PICTURE = (410.0, 410.0 / 1.793)
CENTRES = [[0.30, 0.06], [0.70, 0.06], [0.70, 0.94], [0.30, 0.94], [0.05, 0.50]]
MARKS = np.float32([[(u - 0.5) * PICTURE[0], (v - 0.5) * PICTURE[1]] for u, v in CENTRES])
# Pixels per tangent of the native eye (look records' "pt", 2026-12-21) over the film's scale 4.
PX_PER_RAD = 1430.25 / 4.0


def green(im):
    b, g, r = [im[..., i].astype(int) for i in range(3)]
    return (g >= 120) & (g - r >= 60) & (g - b >= 30)


def magenta(im):  # our fiducials' ring
    b, g, r = [im[..., i].astype(int) for i in range(3)]
    return (r >= 100) & (b >= 80) & (r - g >= 55) & (b - g >= 35)


def blobs(mask, lo=2, hi=400):
    n, _, st, cen = cv2.connectedComponentsWithStats(mask.astype(np.uint8), 8)
    return [(cen[i], st[i, cv2.CC_STAT_AREA]) for i in range(1, n) if lo <= st[i, cv2.CC_STAT_AREA] <= hi]


def fiducials(im):
    """Our fiducials: a solid green disc in a bright magenta ring, drawn by our overlay over everything. VRChat's marks are the other
    way round (magenta inside a green ring): their green is an annulus, its middle not green. [(x, y, disc radius)]."""
    b, g, r = [im[..., i].astype(int) for i in range(3)]
    disc = ((g >= 140) & (g - r >= 45) & (g - b >= 20)).astype(np.uint8)
    ring = (r >= 140) & (b >= 120) & (r - g >= 60)
    n, _, st, cen = cv2.connectedComponentsWithStats(disc, 8)
    H, W = disc.shape
    out = []
    for i in range(1, n):
        x, y, w, h, a = st[i]
        if a < 2 or max(w, h) > 2.5 * max(1, min(w, h)):
            continue
        cx, cy = cen[i]
        if not disc[int(round(cy)), int(round(cx))]:
            continue
        rad = max(1.5, max(w, h) / 2.0)
        yy, xx = np.ogrid[:H, :W]
        y0, y1, x0, x1 = int(max(0, cy - 3 * rad - 2)), int(min(H, cy + 3 * rad + 3)), int(max(0, cx - 3 * rad - 2)), int(min(W, cx + 3 * rad + 3))
        dd = np.hypot(xx[:, x0:x1] - cx, yy[y0:y1, :] - cy)
        ann = (dd > rad * 1.2) & (dd <= rad * 2.2 + 1.5)
        if ann.sum() and ring[y0:y1, x0:x1][ann].mean() >= 0.2:
            out.append((float(cx), float(cy), float(rad)))
    return out


def homographies(pts):
    """Panel units -> frame for the four fiducials, every order that keeps the quad's winding (a rectangle seen from the front)."""
    c = np.mean([p[:2] for p in pts], axis=0)
    ring = sorted(pts, key=lambda p: math.atan2(p[1] - c[1], p[0] - c[0]))
    out = []
    for k in range(4):
        dst = np.float32([ring[(k + i) % 4][:2] for i in range(4)])
        H, _ = cv2.findHomography(FIDUCIALS, dst)
        if H is not None:
            out.append(H)
    return out


def vrchat_marks(im, fid):
    """N4N0's marks as VRChat's camera shows them in the film: a magenta (dim: purple) disc in a green (dim: teal) ring, 3 px far
    away to 20 px close. Components of those colours, our fiducials blanked first. [(x, y)] centres."""
    b, g, r = [im[..., i].astype(int) for i in range(3)]
    purple = (r >= 55) & (b >= 80) & (np.minimum(r, b) - g >= 18)
    teal = (g >= 85) & (b >= 60) & (r <= 140) & (g - r >= 25)
    mm = (purple | teal).astype(np.uint8)
    for x, y, rad in fid:
        cv2.circle(mm, (int(round(x)), int(round(y))), int(math.ceil(rad * 3.0)) + 2, 0, -1)
    mm = cv2.morphologyEx(mm, cv2.MORPH_CLOSE, np.ones((3, 3), np.uint8))
    n, _, st, cen = cv2.connectedComponentsWithStats(mm, 8)
    out = []
    for i in range(1, n):
        a = st[i, cv2.CC_STAT_AREA]
        w, h = st[i, 2], st[i, 3]
        if 3 <= a <= 600 and max(w, h) <= 30 and max(w, h) <= 2.5 * max(1, min(w, h)):
            out.append((float(st[i, 0] + w / 2.0), float(st[i, 1] + h / 2.0)))
    return out


# Farther than this from where our tools put a mark, a mark found is another one (or the tools are not on the panel at all).
NEAR_PX = 40


def frame_offset(im, near_px=NEAR_PX):
    """(median mrad or None, marks matched, fiducials found, marks seen in the frame) for one frame. With four fiducials and VRChat's
    marks in view but none within near_px of our places, the offset is reported as math.inf (the tools are off the panel)."""
    f = fiducials(im)
    if len(f) != 4:
        return None, 0, len(f), 0
    seen = vrchat_marks(im, f)
    if len(seen) < 3:
        return None, 0, 4, len(seen)
    best = None
    for H in homographies(f):
        q = cv2.perspectiveTransform(MARKS.reshape(-1, 1, 2), H).reshape(-1, 2)
        d = []
        for p in q:
            near = [math.hypot(c[0] - p[0], c[1] - p[1]) for c in seen]
            near = [x for x in near if x <= near_px]
            if near:
                d.append(min(near))
        if len(d) >= 3:
            score = (-len(d), statistics.median(d))
            if best is None or score < best[0]:
                best = (score, d)
    if best is None:
        return math.inf, 0, 4, len(seen)
    d = best[1]
    return statistics.median(d) / PX_PER_RAD * 1000.0, len(d), 4, len(seen)


def pct(v, q):
    v = sorted(v)
    return v[min(len(v) - 1, max(0, math.ceil(len(v) * q) - 1))] if v else float('nan')


def table(a):
    turn = Path(a.turn)
    rep = json.loads((turn / 'held-film.json').read_text(encoding='utf-8'))
    labels = a.labels.split(',')
    rows = {}
    for r in rep['runs']:
        if r.get('label') not in labels:
            continue
        for p in r.get('played', []):
            name = p['name']
            frames = sorted((turn / 'film').glob(f"{r['label']}-{name}-[0-9][0-9][0-9]-left.jpg"))
            if not frames:
                continue
            got, none = [], 0
            for fp in frames:
                im = cv2.imread(str(fp))
                if im is None:
                    continue
                mrad, n, nf, ns = frame_offset(im)
                if mrad is None:
                    none += 1
                else:
                    got.append(mrad)
            rows[(r['label'], name)] = (got, none, len(frames))
    names = []
    for (_, n) in rows:
        if n not in names:
            names.append(n)
    print('film-true offset, mrad p50/p90/max over frames on the panel; N+Moff/T: N frames measured, M frames with the tools off the panel (no mark within %d px = %.0f mrad), T filmed' % (NEAR_PX, NEAR_PX / PX_PER_RAD * 1000))
    print(f"{'motion':>20} | " + ' | '.join(f'{l:^26}' for l in labels))
    for n in names:
        cells = []
        for l in labels:
            if (l, n) not in rows:
                cells.append(f"{'-':^26}")
                continue
            got, none, total = rows[(l, n)]
            off = sum(1 for x in got if x == math.inf)
            fin = [x for x in got if x != math.inf]
            cell = f"{statistics.median(fin):4.1f}/{pct(fin, 0.9):5.1f}/{max(fin):5.1f}" if fin else '   -/    -/    -'
            cells.append(f"{cell} {len(fin):3d}+{off:3d}off/{total:3d}")
        print(f'{n:>20} | ' + ' | '.join(cells))
    out = turn / 'film-offsets.json'
    out.write_text(json.dumps({f'{l}|{n}': {'mrad': v[0], 'unmeasured': v[1], 'frames': v[2]} for (l, n), v in rows.items()}), encoding='utf-8')
    return 0


def debug(a):
    im = cv2.imread(a.frame)
    f = fiducials(im)
    mrad, n, nf, ns = frame_offset(im)
    for c in vrchat_marks(im, f):
        cv2.circle(im, (int(c[0]), int(c[1])), 5, (255, 255, 0), 1)
    for x, y, rad in f:
        cv2.circle(im, (int(x), int(y)), int(rad * 3), (0, 255, 0), 1)
    if len(f) == 4:
        for H in homographies(f)[:1]:
            for p in cv2.perspectiveTransform(MARKS.reshape(-1, 1, 2), H).reshape(-1, 2):
                cv2.drawMarker(im, (int(p[0]), int(p[1])), (0, 255, 255), cv2.MARKER_CROSS, 10, 1)
    cv2.imwrite(a.out, im)
    print(json.dumps({'fiducials': [[round(x, 1), round(y, 1)] for x, y, _ in f], 'mrad': mrad, 'marks': n, 'seen': ns}))
    return 0


def synth(shift_px):
    """A dark frame with our four fiducials and N4N0's five marks drawn `shift_px` to the right of where our tools put them."""
    im = np.full((864, 792, 3), 30, np.uint8)
    H = np.float64([[0.6, 0.1, 400], [-0.05, 0.62, 420], [0.0, 0.0002, 1.0]])
    for p in cv2.perspectiveTransform(FIDUCIALS.reshape(-1, 1, 2), H).reshape(-1, 2):
        cv2.circle(im, (int(round(p[0])), int(round(p[1]))), 8, (235, 60, 255), -1)
        cv2.circle(im, (int(round(p[0])), int(round(p[1]))), 4, (140, 255, 60), -1)
    for p in cv2.perspectiveTransform(MARKS.reshape(-1, 1, 2), H).reshape(-1, 2):
        cv2.circle(im, (int(round(p[0] + shift_px)), int(round(p[1]))), 4, (150, 130, 40), -1)
        cv2.circle(im, (int(round(p[0] + shift_px)), int(round(p[1]))), 2, (150, 50, 105), -1)
    return im


def self_test(_a):
    m0, n0, _, _ = frame_offset(synth(0))
    m6, n6, _, _ = frame_offset(synth(6))
    moff, _, _, _ = frame_offset(synth(120))
    assert moff == math.inf, moff
    # The film's grain is one pixel (2.8 mrad): a mark drawn on our place reads within 1.25 px, 6 px off reads 6 +- 1.5 px.
    assert n0 == 5 and m0 < 1.25 / PX_PER_RAD * 1000, (m0, n0)
    assert n6 >= 4 and abs(m6 - 6 / PX_PER_RAD * 1000) < 1.5 / PX_PER_RAD * 1000, (m6, n6)
    m, n, nf, _ = frame_offset(np.full((864, 792, 3), 30, np.uint8))
    assert m is None and nf == 0
    print(f'self-test PASSED (on the panel {m0:.1f} mrad, 6 px off {m6:.1f} mrad)')
    return 0


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest='cmd', required=True)
    t = sub.add_parser('table')
    t.add_argument('--turn', required=True)
    t.add_argument('--labels', default='main,solve,clock')
    d = sub.add_parser('debug')
    d.add_argument('--frame', required=True)
    d.add_argument('--out', required=True)
    sub.add_parser('self-test')
    a = ap.parse_args()
    return {'table': table, 'debug': debug, 'self-test': self_test}[a.cmd](a)


if __name__ == '__main__':
    sys.exit(main())
