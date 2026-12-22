"""Scores hs_live.py's films offline: how long each page took to take its final picture, whether the branch's final picture is
main's, and the sheets.

    python hs_score.py self-test
    python hs_score.py score --out <turn folder>        (fill.md, fill.json, sheet-*.jpg, final-*.jpg)
"""
import argparse, json, math, re, sys, tempfile, types
from pathlib import Path

import cv2
import numpy as np

import hs_live as hl

HERE = Path(__file__).resolve().parent


def load_film(folder):
    m = json.loads((folder / 'meta.json').read_text(encoding='utf-8'))
    t, im = [], []
    for l in (folder / 'f-motion.jsonl').read_text(encoding='utf-8').splitlines():
        j = json.loads(l)
        s = j['before_qpc'] - m['event']
        if any(a - m['event'] - 0.03 <= s <= b - m['event'] + 0.35 for a, b in m['nudges']):
            continue
        i = cv2.imread(j['path'])
        if i is not None:
            t.append(s)
            im.append(i)
    return m, t, im


def screen_box(t, im):
    """The screen's rectangle: the largest piece that differs between before the event and the end (Home opens it)."""
    before = np.median([i for s, i in zip(t, im) if s < 0], axis=0)
    last = np.median([i for s, i in zip(t, im) if s >= t[-1] - 2.0], axis=0)
    d = (np.abs(last - before).max(axis=2) > 18).astype('uint8')
    d = cv2.morphologyEx(d, cv2.MORPH_CLOSE, np.ones((15, 15), 'uint8'))
    d = cv2.morphologyEx(d, cv2.MORPH_OPEN, np.ones((9, 9), 'uint8'))
    n, _, st, _ = cv2.connectedComponentsWithStats(d)
    if n < 2:
        return None
    k = 1 + int(st[1:, 4].argmax())
    return tuple(int(v) for v in st[k][:4])


def arrivals(t, im, box, cell=8, tol=7.0):
    """Seconds after the event at which each changed cell of the screen took its final picture for good."""
    x, y, w, h = box
    s = np.stack([cv2.resize(i[y:y + h, x:x + w].astype('float32'), (w // cell, h // cell), interpolation=cv2.INTER_AREA) for i in im])
    t = np.array(t)
    f = np.median(s[t >= t[-1] - 2.0], axis=0)
    d = np.abs(s - f).max(axis=3)
    level = np.maximum(tol, d[t >= t[-1] - 2.0].max(axis=0) * 1.3)
    changed = d[t < 0].mean(axis=0) > level + 4
    out, after = [], np.nonzero(t >= 0)[0]
    for cy, cx in zip(*np.nonzero(changed)):
        wrong = [k for k in after if d[k, cy, cx] > level[cy, cx]]
        out.append(0.0 if not wrong else float(t[min(wrong[-1] + 1, len(t) - 1)]))
    return sorted(out)


def still(folder):
    s = [cv2.imread(str(p)) for p in sorted(folder.glob('s-*-left.jpg'))]
    return np.median(s, axis=0).astype('uint8') if s else None


def unlike(a, b, box, cell=16, level=25):
    """Native 16 px cells whose pictures differ by more than `level` on average, b aligned on a: (count, cells, mean, shift)."""
    x, y, w, h = [int(4 * v) for v in box]
    A, B = (cv2.GaussianBlur(i[y:y + h, x:x + w], (5, 5), 0) for i in (a, b))
    gray = lambda i: cv2.cvtColor(i, cv2.COLOR_BGR2GRAY).astype('float32')
    (dx, dy), _ = cv2.phaseCorrelate(gray(A), gray(B))
    if max(abs(dx), abs(dy)) < 40:
        B = cv2.warpAffine(B, np.float32([[1, 0, -dx], [0, 1, -dy]]), (B.shape[1], B.shape[0]), borderMode=cv2.BORDER_REPLICATE)
    d = np.abs(A.astype('int16') - B.astype('int16')).max(axis=2).astype('float32')[24:-24, 24:-24]
    c = cv2.resize(d, (d.shape[1] // cell, d.shape[0] // cell), interpolation=cv2.INTER_AREA)
    return int((c > level).sum()), int(c.size), round(float(d.mean()), 2), (round(float(dx), 1), round(float(dy), 1))


def score(a):
    out = Path(a.out)
    films = {}
    for f in sorted((out / 'fill').iterdir()):
        if (f / 'meta.json').exists() and (f / 'f-motion.jsonl').exists():
            m, t, im = load_film(f)
            if len(im) > 20:
                films[(m['label'], m['rate'], m['page'], m['rep'])] = (m, t, im, f)
    boxes = [b for k, (m, t, im, f) in films.items() if k[2] == 'home' and m.get('opened') and (b := screen_box(t, im))]
    if not boxes:
        print('no screen seen in any Home film')
        return 1
    box = tuple(int(np.median([b[k] for b in boxes])) for k in range(4))
    print('screen box', box, 'of', boxes)
    rows, lines = [], [f'The screen in the film: {box} (film pixels, 1/4 of the eye). Seconds from the event.', '',
                       '| page | VRChat | app | rep | fps | half | 90 % | 99 % | all | cells | app log |', '|---|---|---|---|---|---|---|---|---|---|---|']
    for k in sorted(films, key=lambda k: (k[2], k[1], k[0], k[3])):
        m, t, im, f = films[k]
        v = arrivals(t, im, box)
        q = [round(v[min(len(v) - 1, int(len(v) * p))], 2) for p in (0.5, 0.9, 0.99, 1.0)] if len(v) > 20 else [None] * 4
        rows.append({'label': k[0], 'rate': k[1], 'page': k[2], 'rep': k[3], 'fps': m['vrchat_fps'], 't': q, 'cells': len(v)})
        log = '; '.join(re.sub(r'^\S+ ', '', x) for x in m.get('log', []))
        lines.append(f"| {k[2]} | {k[1]} | {k[0]} | {k[3]} | {m['vrchat_fps']} | {q[0]} | {q[1]} | {q[2]} | {q[3]} | {len(v)} | {log[:400]} |")
    lines += ['', '| page | compared with the first main picture | cells unlike | mean difference | shift px |', '|---|---|---|---|---|']
    pics = {k: still(v[3]) for k, v in films.items()}
    for page in ('home', 'results'):
        keys = [k for k in sorted(pics, key=lambda k: (k[0] != 'main', k[1], k[3])) if k[2] == page and pics[k] is not None]
        for o in keys[1:]:
            n, c, mean, sh = unlike(pics[keys[0]], pics[o], box)
            lines.append(f'| {page} | {o[0]} {o[1]} rep {o[3]} | {n} of {c} | {mean} | {sh} |')
    (out / 'fill.md').write_text('\n'.join(lines) + '\n', encoding='utf-8')
    (out / 'fill.json').write_text(json.dumps(rows, indent=1), encoding='utf-8')
    print('\n'.join(lines))
    # Sheets: a row a run, a column a moment, the screen alone.
    x, y, w, h = box
    pad = 10
    wide = 380
    for page, moments in (('home', (0.1, 0.3, 0.6, 1.0, 1.5, 2.5, 4.0, 'end')), ('results', (0.3, 1.0, 1.5, 2.0, 3.0, 5.0, 8.0, 'end'))):
        for rate in sorted({k[1] for k in films}):
            sheet = []
            for label in ('main', 'branch'):
                for rep in (1, 2):
                    if (label, rate, page, rep) not in films:
                        continue
                    m, t, im, f = films[(label, rate, page, rep)]
                    tiles = []
                    for at in moments:
                        k = len(t) - 1 if at == 'end' else int(np.argmin([abs(s - at) for s in t]))
                        c = im[k][max(0, y - pad):y + h + pad, max(0, x - pad):x + w + pad]
                        c = cv2.resize(c, (wide, int(wide * (h + 2 * pad) / (w + 2 * pad))), interpolation=cv2.INTER_AREA)
                        c = cv2.copyMakeBorder(c, 26, 4, 3, 3, cv2.BORDER_CONSTANT, value=(24, 24, 24))
                        cv2.putText(c, f'{label} {rep}  {t[k]:.2f} s', (8, 19), cv2.FONT_HERSHEY_SIMPLEX, 0.55, (255, 255, 255), 1, cv2.LINE_AA)
                        tiles.append(c)
                    sheet.append(np.hstack(tiles))
            if sheet:
                cv2.imwrite(str(out / f'sheet-{page}-{rate}.jpg'), np.vstack(sheet), [cv2.IMWRITE_JPEG_QUALITY, 88])
                print('sheet', out / f'sheet-{page}-{rate}.jpg')
    for page in ('home', 'results'):       # the final pictures, native, main left and branch right
        for rate in sorted({k[1] for k in films}):
            two = [pics.get((l, rate, page, 1)) for l in ('main', 'branch')]
            if all(p is not None for p in two):
                X, Y, Wd, Hd = [4 * v for v in (max(0, x - pad), max(0, y - pad), w + 2 * pad, h + 2 * pad)]
                cv2.imwrite(str(out / f'final-{page}-{rate}.jpg'), np.hstack([p[Y:Y + Hd, X:X + Wd] for p in two]), [cv2.IMWRITE_JPEG_QUALITY, 88])
    for f in sorted((out / 'place').glob('*/meta.json')):
        m, t, im = load_film(f.parent)
        tiles = []
        for at in (-0.5, 1.5, 2.2, 2.6, 3.0, 3.5, 4.5, 6, 8, 11):
            k = int(np.argmin([abs(s - at) for s in t]))
            c = cv2.resize(im[k], (im[k].shape[1] // 2, im[k].shape[0] // 2), interpolation=cv2.INTER_AREA)
            cv2.putText(c, f'{f.parent.name} {t[k]:.2f} s', (8, 22), cv2.FONT_HERSHEY_SIMPLEX, 0.6, (255, 255, 255), 1, cv2.LINE_AA)
            tiles.append(c)
        cv2.imwrite(str(out / f'sheet-place-{f.parent.name}.jpg'), np.vstack([np.hstack(tiles[:5]), np.hstack(tiles[5:])]), [cv2.IMWRITE_JPEG_QUALITY, 88])
        print('sheet', out / f'sheet-place-{f.parent.name}.jpg')
    return 0


def self_test(_):
    ok = True
    r = json.loads((HERE / 'press-recipe-size1.json').read_text(encoding='utf-8'))
    # The recipe's own frames (each read back by the app's Pointer) come out of `finger` with one geometry.
    s = r['steps'][0]
    x, y, z = s['x'] / hl.PW * hl.W - hl.W / 2, hl.HT / 2 - s['y'] / hl.PH * hl.HT, -0.06
    d, fr = [math.dist((x, y, z), c) for c in hl.RECEIVERS], s['frames'][0]['tip']
    reach = (d[0] - d[1]) / (fr[1] - fr[0])
    sender = d[0] - (1 - fr[0]) * reach
    aims = [abs(hl.proximities((x, y, z - k / 2000), reach, sender)[3] - s['frames'][0]['aim'][3]) for k in range(1000)]
    aim = aims.index(min(aims)) / 2000
    worst = max(abs(p - q) for s in r['steps'] for (tip, a), f in zip(hl.finger(s['x'], s['y'], reach, sender, aim), s['frames'])
                for p, q in zip(tip + a, f['tip'] + f['aim']))
    print(f'geometry from the recipe: reach {reach:.4f}, sender {sender:.4f}, aim {aim:.4f}; worst difference {worst:.5f}')
    ok &= worst < 0.002
    by = {re.sub(r"Key\('(.)'\)", r'\1', s['target']): (s['x'], s['y']) for s in r['steps']}
    ok &= by['o'] == hl.TARGETS['o'] and by['YouTube'] == hl.TARGETS['YouTube'] and by['Search'] == hl.TARGETS['Search'] and by['i'][0] - 4 * 96 == hl.TARGETS['r'][0]
    m = hl.message('/avatar/parameters/N4N0/Menu', True)
    ok &= len(m) % 4 == 0 and b',T\0\0' in m
    with tempfile.TemporaryDirectory() as td:
        rng = np.random.default_rng(1)
        art = cv2.resize(rng.integers(60, 230, (18, 32, 3), 'uint8'), (448, 252), interpolation=cv2.INTER_NEAREST)
        for label, band_s, lost in (('main', 0.12, False), ('branch', 0.04, True)):
            f = Path(td) / 'fill' / f'{label}-20-home-1'
            f.mkdir(parents=True)
            with open(f / 'f-motion.jsonl', 'w') as log:
                for k in range(135):
                    t = k / 15
                    i = np.full((929, 851, 3), 90, 'uint8') + rng.integers(0, 5, (929, 851, 3), 'uint8')
                    n = 0 if t < 1 else min(16, int((t - 1) / band_s) + 1)
                    if n:
                        i[300:552, 200:648] = 20
                        i[300:552, 200:200 + 28 * n] = art[:, :28 * n]
                        if lost:
                            i[330:350, 230:250] = 20
                    p = str(f / f'f-{k:03}-left.jpg')
                    cv2.imwrite(p, i)
                    log.write(json.dumps({'before_qpc': 100 + t, 'path': p}) + '\n')
            big = cv2.resize(i, None, fx=4, fy=4, interpolation=cv2.INTER_NEAREST)
            for k in range(3):
                cv2.imwrite(str(f / f's-{k:03}-left.jpg'), big)
            (f / 'meta.json').write_text(json.dumps({'event': 101.0, 'nudges': [[106.6, 107.0]], 'vrchat_fps': 20, 'label': label, 'rate': '20', 'page': 'home',
                                                     'rep': 1, 'opened': 'Home', 'log': []}))
        ok &= score(types.SimpleNamespace(out=td)) == 0
        rows = {x['label']: x for x in json.loads((Path(td) / 'fill.json').read_text())}
        ok &= 1.5 < rows['main']['t'][3] < 2.2 and 0.4 < rows['branch']['t'][3] < 0.9
        n = int(re.search(r'branch 20 rep 1 \| (\d+) of', (Path(td) / 'fill.md').read_text()).group(1))
        print('cells unlike with a lost block:', n)
        ok &= 10 <= n <= 60
    print('hs_score self-test', 'PASSED' if ok else 'FAILED')
    return 0 if ok else 1


if __name__ == '__main__':
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest='cmd', required=True)
    sub.add_parser('self-test')
    s = sub.add_parser('score')
    s.add_argument('--out', required=True)
    a = ap.parse_args()
    sys.exit(self_test(a) if a.cmd == 'self-test' else score(a))
