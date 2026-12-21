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
FILM_W, FILM_H = 792, 864   # the left eye's film the projection K below was calibrated on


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


# The film's own projection, calibrated on 167 frames of 2026-12-21 that show all four fiducials (cv2.calibrateCamera, no
# distortion, 0.12 px RMS): the sandbox headset's left eye (driver.cpp: tangents 1.376 left, 0.839 right, 0.895 up, 1.376 down).
K = np.float64([[358.48, 0.0, 491.67], [0.0, 380.38, 340.30], [0.0, 0.0, 1.0]])


def poses3(pts):
    """Panel units -> frame from three fiducials (the fourth out of the picture, as main's panel often sat): the rectangle's pose by
    P3P through the eye's own projection, for every assignment to three of the four corners; poses with the panel behind the eye or
    seen from its back are dropped. As 3x3 homographies of the panel's plane."""
    out = []
    for missing in range(4):
        corners = [i for i in range(4) if i != missing]
        for perm in itertools.permutations(range(3)):
            obj = np.float64([[FIDUCIALS[c][0], FIDUCIALS[c][1], 0.0] for c in corners])
            img = np.float64([pts[perm[i]][:2] for i in range(3)])
            try:
                n, rv, tv = cv2.solveP3P(obj, img, K, None, flags=cv2.SOLVEPNP_P3P)
            except cv2.error:
                continue
            for r, t in zip(rv or [], tv or []):
                R, _ = cv2.Rodrigues(r)
                t = np.asarray(t).reshape(3)
                if t[2] <= 0 or R[2, 2] >= 0:
                    continue
                H = K @ np.column_stack([R[:, 0], R[:, 1], t])
                out.append(H / H[2, 2])
    return out


def homography_check(pts):
    """The four-fiducial homography against the eye's projection: a PnP pose through K reprojects the four within this (px)."""
    obj = np.float64([[x, y, 0.0] for x, y in FIDUCIALS])
    best = None
    for H in homographies(pts):
        dst = cv2.perspectiveTransform(FIDUCIALS.reshape(-1, 1, 2), H).reshape(-1, 2).astype(np.float64)
        ok, r, t = cv2.solvePnP(obj, dst, K, None, flags=cv2.SOLVEPNP_IPPE)
        if ok:
            e = np.abs(cv2.projectPoints(obj, r, t, K, None)[0].reshape(-1, 2) - dst).max()
            best = e if best is None else min(best, e)
    return best


def match(maps, seen, near_px):
    best = None
    for H in maps:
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
    return best


def frame_offset(im, near_px=NEAR_PX, fid=None):
    """(median mrad or None, marks matched, fiducials found, marks seen in the frame) for one frame: through the four fiducials'
    homography, or with three of them in the picture the panel's pose by P3P through the eye's projection (its difference from the
    homography measured on frames showing all four: `three-check`). With VRChat's marks in view but none within near_px of our places, the offset is math.inf (the
    tools are off the panel). A film of another size (another eye texture over the probe's scale) is first brought to the
    calibrated 792x864, the same field of view."""
    if im.shape[1] != FILM_W or im.shape[0] != FILM_H:
        im = cv2.resize(im, (FILM_W, FILM_H), interpolation=cv2.INTER_AREA if im.shape[1] > FILM_W else cv2.INTER_LINEAR)
    every = fiducials(im)
    f = every if fid is None else fid
    if len(f) not in (3, 4):
        return None, 0, len(f), 0
    seen = vrchat_marks(im, every)
    if len(seen) < 3:
        return None, 0, len(f), len(seen)
    best = match(homographies(f) if len(f) == 4 else poses3(f), seen, near_px)
    if best is None:
        return math.inf, 0, len(f), len(seen)
    d = best[1]
    return statistics.median(d) / PX_PER_RAD * 1000.0, len(d), len(f), len(seen)


def three_check(a):
    """On frames that show all four fiducials: the offset through the homography against each three-fiducial affine fit."""
    import glob
    diffs, pnp = [], []
    for fp in sorted(glob.glob(str(Path(a.turn) / 'film' / f'{a.prefix}-[0-9][0-9][0-9]-left.jpg')))[::a.every]:
        im = cv2.imread(fp)
        f = fiducials(im)
        if len(f) != 4:
            continue
        m4 = frame_offset(im, fid=f)[0]
        if m4 is None or m4 == math.inf:
            continue
        for k in range(4):
            m3 = frame_offset(im, fid=[x for i, x in enumerate(f) if i != k])[0]
            if m3 is not None and m3 != math.inf:
                diffs.append(m3 - m4)
        e = homography_check(f)
        if e is not None:
            pnp.append(e)
    if not diffs:
        print('three-check: no frame with four fiducials and marks')
        return 1
    ad = sorted(abs(x) for x in diffs)
    print(f'three-check {a.prefix}: {len(diffs)} three-fiducial fits against the four-fiducial one: mean {statistics.mean(diffs):+.2f} mrad, '
          f'|diff| p50 {statistics.median(ad):.2f} p90 {pct(ad, 0.9):.2f} mrad; the eye\'s projection reprojects the four fiducials within {statistics.median(pnp) if pnp else float("nan"):.2f} px (median)')
    return 0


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
    c = sub.add_parser('three-check')
    c.add_argument('--turn', required=True)
    c.add_argument('--prefix', required=True)
    c.add_argument('--every', type=int, default=4)
    a = ap.parse_args()
    return {'table': table, 'debug': debug, 'self-test': self_test, 'three-check': three_check}[a.cmd](a)


if __name__ == '__main__':
    sys.exit(main())
