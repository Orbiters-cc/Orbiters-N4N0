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


SHARES = (0.5, 0.1, 0.03, 0.01)
BOX = (521, 444, 739, 364)       # N4N0's screen in the film with the head at rest (1222-hs4; found by its pictures it was wrong there)
ROWS = (89, 141, 196, 252, 312)  # the results' thumbnails, their middles down the box; 40 to 100 across it


def settled(t, d, noise, least):
    """The time after the event from which `d` (how far each picture is from the last) stays as low as at the end; one picture alone
    is no news. A film that never settles says its last second."""
    d = np.array([np.median(d[max(0, k - 1):k + 2]) for k in range(len(d))])
    late = [k for k in range(len(t)) if t[k] >= 0 and d[k] > max(least, noise)]
    return round(float(t[min(late[-1] + 1, len(t) - 1)]), 2) if late else 0.0


def arrivals(t, im, page):
    """Seconds after the event until no more than each of SHARES of the page's lit things (letters, icons, buttons) was still unlike
    the last picture; for the results also until each row's thumbnail was as it stayed. The world moves behind the clear screen, so
    only what is lit counts. Also how many cells that is, and how much fine detail each thumbnail ends with."""
    x, y, w, h = BOX
    t = np.array(t)
    c = np.stack([cv2.resize(i[y:y + h, x:x + w], (w // 4, h // 4), interpolation=cv2.INTER_AREA) for i in im]).astype('int16')
    end = t >= t[-1] - 1.5
    last, before = np.median(c[end], axis=0), np.median(c[t < 0], axis=0)
    lit = np.zeros(last.shape[:2], bool)
    lit[8:-6, 8:142] = True
    if page == 'results':
        lit[14:, :28] = False
    lit &= (last.max(axis=2) > 75) & (np.abs(last - before).max(axis=2) > 25)
    if lit.sum() < 100:
        return None, int(lit.sum()), [], []
    wrong = (np.abs(c - last).max(axis=3) > 28)[:, lit].mean(axis=1)
    out = [settled(t, wrong, wrong[end].max(), s) for s in SHARES]
    rows, detail = [], []
    for cy in ROWS if page == 'results' else ():
        r = np.stack([i[y + cy - 16:y + cy + 16, x + 40:x + 100] for i in im]).astype('int16')
        d = np.abs(r - np.median(r[end], axis=0)).mean(axis=(1, 2, 3))
        rows.append(settled(t, d, d[end].max() * 1.6, 2.0))
        detail.append(round(float(np.abs(np.diff(np.median(r[end], axis=0).mean(axis=2), axis=1)).mean()), 2))
    return out, int(lit.sum()), rows, detail


def coarse(rows):
    """A thumbnail that ends with well under the detail the same one has in another film stayed coarse: its time is the turn's failure,
    not a time (None)."""
    for page in {r['page'] for r in rows}:
        of = [r for r in rows if r['page'] == page and r['detail']]
        for k in range(len(ROWS) if of else 0):
            most = max(r['detail'][k] for r in of)
            for r in of:
                if r['detail'][k] < 0.7 * most:
                    r['thumbs'][k] = None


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


PAGES = ('home-again', 'results')


def trace_of(out, where):
    """The app's trace between two sizes of its file (hs_live's notes): rows (seconds, kind, value)."""
    n, a, b = where
    f = sorted(out.glob(f'trace-{n}-*.txt'))
    if not f:
        return []
    rows = []
    for l in f[0].read_bytes()[a:b].decode('utf-8', 'replace').splitlines()[1:-1]:      # its two ends may be cut lines
        p = l.split()
        if len(p) == 3:
            rows.append((int(p[0]) / 1e6, p[1], int(p[2])))
    return rows


def signal(rows, apart=0.004):
    """SteamVR's frames of VRChat beside what VRChat itself sent once a frame, its contacts' values: (frames told, groups of contact
    values, how many frames were told between two groups, as counts of 0, 1, 2, 3+)."""
    f = [t for t, k, _ in rows if k == 'f']
    c = [t for t, k, _ in rows if k == 'c']
    groups = [t for i, t in enumerate(c) if i == 0 or t - c[i - 1] > apart]
    between = [sum(a <= t < b for t in f) for a, b in zip(groups, groups[1:])]
    return len(f), len(groups), [sum(min(n, 3) == k for n in between) for k in range(4)]


def steps(rows):
    """Between two steps' pointers: the fewest and the median frames told, and the shortest and the median milliseconds."""
    s = [t for t, k, _ in rows if k == 's']
    f = [t for t, k, _ in rows if k == 'f']
    n = sorted(sum(a < t <= b for t in f) for a, b in zip(s, s[1:]))
    ms = sorted(round(1000 * (b - a)) for a, b in zip(s, s[1:]))
    return (n[0], n[len(n) // 2], ms[0], ms[len(ms) // 2]) if n else None


def traces(out):
    events = out / 'events-turn.json'
    lines = []
    if not events.exists():
        return lines
    ev = json.loads(events.read_text(encoding='utf-8'))
    sig = [e for e in ev if e.get('step') == 'signal']
    if sig:
        lines += ['', "| signal: hand swaying | VRChat fps | frames told | groups of contact values | frames between two groups: 0, 1, 2, 3+ |", '|---|---|---|---|---|']
        lines += [f"| {e['label']} {e['rate']} | {e['vrchat_fps']} | {n} | {g} | {b} |" for e in sig for n, g, b in [signal(trace_of(out, e['trace']))]]
    got = [(e, steps(trace_of(out, e['trace']))) for e in ev if e.get('step') == 'fill' and e.get('trace')]
    if any(g for _, g in got):
        lines += ['', '| steps of | fewest frames apart | median | shortest ms | median ms |', '|---|---|---|---|---|']
        lines += [f"| {e['label']} {e['rate']} {e['page']} | {g[0]} | {g[1]} | {g[2]} | {g[3]} |" for e, g in got if g]
    return lines


def pairs(rows):
    """Main beside the branch, film by film (the same page, rate and turn): the median of each and how many of the pairs the branch won."""
    lines = ['', '| page | VRChat | what | main (films) | branch (films) | branch sooner in |', '|---|---|---|---|---|---|']
    fine = {(r['label'], r['rate'], r['page'], r['rep']): r for r in rows if r['t'][0] is not None and r['rate_ok']}
    whats = {'half there': lambda r: r['t'][0], '97 % there': lambda r: r['t'][2], '99 % there': lambda r: r['t'][3],
             'first thumbnail stays': lambda r: min(v or 99 for v in r['thumbs']),
             'every thumbnail stays (99: one stays coarse)': lambda r: max(99 if v is None else v for v in r['thumbs'])}
    for page in PAGES:
        for rate in ('full', '20'):
            for what, of in whats.items():
                if 'thumb' in what and page != 'results':
                    continue
                got = {l: {k[3]: of(r) for k, r in fine.items() if k[:3] == (l, rate, page)} for l in ('main', 'branch')}
                both = sorted(got['main'].keys() & got['branch'].keys())
                mid = [f"{np.median(list(v.values())):.2f} ({len(v)})" if v else '-' for v in got.values()]
                lines.append(f"| {page} | {rate} | {what} | {mid[0]} | {mid[1]} | {sum(got['branch'][k] < got['main'][k] for k in both)} of {len(both)} |")
    return lines


def score(a):
    out = Path(a.out)
    films, voids = {}, []
    for f in sorted((out / 'fill').iterdir()):
        if (f / 'meta.json').exists() and (f / 'f-motion.jsonl').exists():
            m, t, im = load_film(f)
            if m.get('void'):
                voids.append(f"- {f.name}: {m['void']}")
            elif len(im) > 20:
                films[(m['label'], m['rate'], m['page'], m['rep'])] = (m, t, im, f)
    if not films:
        print('no film of a page asked for')
        return 1
    box = BOX
    rows, lines = [], [f'The screen in the film: {box} (film pixels, 1/4 of the eye). Seconds from the event.', '',
                       '| page | VRChat | app | rep | fps | half there | 90 % | 97 % | 99 % | thumbnails as they stay, rows 1 to 5 | cells | app log |', '|---|---|---|---|---|---|---|---|---|---|---|---|']
    order = lambda k: (k[2], k[1], k[0], k[3])
    for k in sorted(films, key=order):
        m, t, im, f = films[k]
        q, cells, thumbs, detail = arrivals(t, im, k[2])
        q = q or [None] * 4
        rows.append({'label': k[0], 'rate': k[1], 'page': k[2], 'rep': k[3], 'fps': m['vrchat_fps'], 't': q, 'cells': cells, 'thumbs': thumbs, 'detail': detail, 'rate_ok': m.get('rate_ok', True)})
        films[k] = (*films[k], q, cells, thumbs)
    coarse(rows)
    for k, r in zip(sorted(films, key=order), rows):
        m, t, im, f, q, cells, thumbs = films[k]
        fps = m['vrchat_fps'] if m.get('rate_ok', True) else f"{m['vrchat_fps']} NOT AT ITS RATE"
        films[k] = films[k][:4]
        log = '; '.join(re.sub(r'^\S+ ', '', x) for x in m.get('log', []))
        lines.append(f"| {k[2]} | {k[1]} | {k[0]} | {k[3]} | {fps} | {q[0]} | {q[1]} | {q[2]} | {q[3]} | {' '.join('COARSE' if v is None else str(v) for v in thumbs)} | {cells} | {log[:400]} |")
    lines += pairs(rows)
    if voids:
        lines += ['', 'Void, not of the page asked for:', *voids]
    lines += ['', '| page | compared with the first picture of Home, or of the same results | cells unlike | mean difference | shift px |', '|---|---|---|---|---|']
    pics = {k: still(v[3]) for k, v in films.items()}
    # Home is one page whatever came before it, so all of its films are compared with the first; the results by query.
    for group in (('home-again',), ('results',)):
        keys = [k for k in sorted(pics, key=lambda k: (group.index(k[2]) if k[2] in group else 9, k[0] != 'main', k[1] == '20', k[3])) if k[2] in group and pics[k] is not None]
        for o in keys[1:]:
            n, c, mean, sh = unlike(pics[keys[0]], pics[o], box)
            lines.append(f'| {o[2]} | {o[0]} {o[1]} rep {o[3]} | {n} of {c} | {mean} | {sh} |')
    lines += traces(out)
    (out / 'fill.md').write_text('\n'.join(lines) + '\n', encoding='utf-8')
    (out / 'fill.json').write_text(json.dumps(rows, indent=1), encoding='utf-8')
    print('\n'.join(lines))
    # Sheets: a row a run, a column a moment, the screen alone.
    x, y, w, h = box
    pad = 10
    wide = 380
    home, listed = (0.1, 0.3, 0.6, 1.0, 1.5, 2.5, 4.0, 'end'), (1.0, 2.0, 4.0, 6.0, 8.0, 11.0, 14.0, 'end')
    for page, moments in ((p, listed if p.startswith('results') else home) for p in PAGES):
        for rate in sorted({k[1] for k in films}):
            sheet = []
            for label in ('main', 'branch'):
                for rep in range(1, hl.REPS + 1):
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
    for page in PAGES:       # the final pictures, native, main left and branch right
        for rate in sorted({k[1] for k in films}):
            two = [next((pics[k] for k in sorted(pics) if k[:3] == (l, rate, page)), None) for l in ('main', 'branch')]
            if all(p is not None for p in two):
                X, Y, Wd, Hd = [4 * v for v in (max(0, x - pad), max(0, y - pad), w + 2 * pad, h + 2 * pad)]
                cv2.imwrite(str(out / f'final-{page}-{rate}.jpg'), np.hstack([p[Y:Y + Hd, X:X + Wd] for p in two]), [cv2.IMWRITE_JPEG_QUALITY, 88])
    every = [(k, pics[k]) for k in sorted(pics, key=lambda k: (k[0] != 'main', k[1] == '20', PAGES.index(k[2]), k[3])) if pics[k] is not None]
    if every:       # all the final pictures, a cycle a row
        X, Y, Wd, Hd = [4 * v for v in (max(0, x - pad), max(0, y - pad), w + 2 * pad, h + 2 * pad)]
        rows_of = {}
        for k, p in every:
            c = cv2.convertScaleAbs(cv2.resize(p[Y:Y + Hd, X:X + Wd], (620, int(620 * Hd / Wd)), interpolation=cv2.INTER_AREA), alpha=1.6)
            cv2.putText(c, f'{k[0]} {k[1]} {k[2]} {k[3]}', (8, 20), cv2.FONT_HERSHEY_SIMPLEX, 0.6, (255, 255, 255), 2, cv2.LINE_AA)
            rows_of.setdefault((k[0], k[1]), {})[k[2:]] = c
        blank = np.zeros_like(c)
        cv2.imwrite(str(out / 'final-all.jpg'), np.vstack([np.hstack([v.get((p, r), blank) for p in PAGES for r in range(1, hl.REPS + 1)]) for v in rows_of.values()]), [cv2.IMWRITE_JPEG_QUALITY, 88])
        print('all final pictures', out / 'final-all.jpg')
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
        x, y, w, h = BOX
        art = cv2.resize(rng.integers(100, 230, (18, 32, 3), 'uint8'), (w, h), interpolation=cv2.INTER_NEAREST)
        for label, page, band_s, lost in (('main', 'home-again', 0.12, False), ('branch', 'home-again', 0.04, True),
                                          ('main', 'results', 0.12, False), ('branch', 'results', 0.04, True)):
            f = Path(td) / 'fill' / f'{label}-20-{page}-1'
            f.mkdir(parents=True)
            with open(f / 'f-motion.jsonl', 'w') as log:
                for k in range(135):
                    t = k / 15
                    i = np.full((1375, 1260, 3), 40, 'uint8') + rng.integers(0, 5, (1375, 1260, 3), 'uint8')
                    n = 0 if t < 1 else min(16, int((t - 1) / band_s) + 1)
                    if n:
                        i[y:y + h, x:x + w] = 20
                        i[y:y + h, x:x + w * n // 16] = art[:, :w * n // 16]
                        for r, cy in enumerate(ROWS if page == 'results' else ()):     # one thumbnail a second (the branch: two)
                            if t - 1 < (r + 1) * (0.5 if lost else 1):
                                i[y + cy - 16:y + cy + 16, x + 40:x + 100] = 20
                        if lost:
                            i[y + 30:y + 50, x + 230:x + 250] = 20
                    p = str(f / f'f-{k:03}-left.jpg')
                    cv2.imwrite(p, i)
                    log.write(json.dumps({'before_qpc': 100 + t, 'path': p}) + '\n')
            big = cv2.resize(i, None, fx=4, fy=4, interpolation=cv2.INTER_NEAREST)
            for k in range(3):
                cv2.imwrite(str(f / f's-{k:03}-left.jpg'), big)
            (f / 'meta.json').write_text(json.dumps({'event': 101.0, 'nudges': [[106.6, 107.0]], 'vrchat_fps': 20, 'label': label, 'rate': '20', 'page': page,
                                                     'rep': 1, 'void': None, 'log': []}))
        other = Path(td) / 'fill' / 'main-20-results-2'
        other.mkdir()
        for n in ('f-motion.jsonl', 'meta.json'):
            m = (other.parent / 'main-20-results-1' / n).read_text()
            (other / n).write_text(json.dumps({**json.loads(m), 'rep': 2, 'void': 'another page'}) if n == 'meta.json' else m)
        ok &= score(types.SimpleNamespace(out=td)) == 0
        said, every = (Path(td) / 'fill.md').read_text(), json.loads((Path(td) / 'fill.json').read_text())
        ok &= 'main-20-results-2: another page' in said and '| results | 20 | every thumbnail stays (99: one stays coarse) |' in said and '1 of 1 |' in said and len(every) == 4
        thumbs = {r['label']: r['thumbs'] for r in every if r['page'] == 'results'}
        print('thumbnails', thumbs)
        ok &= all(abs(v - (r + 1) * s) < 0.35 for l, s in (('main', 1), ('branch', 0.5)) for r, v in enumerate(thumbs[l]))
        rows = {r['label']: r for r in every if r['page'] == 'home-again'}
        ok &= 1.2 < rows['main']['t'][3] < 2.2 and 0.4 < rows['branch']['t'][3] < 0.9
        n = int(re.search(r'home-again \| branch 20 rep 1 \| (\d+) of', (Path(td) / 'fill.md').read_text()).group(1))
        print('cells unlike with a lost block:', n)
        ok &= 10 <= n <= 60
    two = [{'page': 'results', 'detail': [9, 9, 3, 9, 9], 'thumbs': [1, 1, 1, 1, 1]}, {'page': 'results', 'detail': [9] * 5, 'thumbs': [2] * 5}]
    coarse(two)
    ok &= two[0]['thumbs'] == [1, 1, None, 1, 1] and two[1]['thumbs'] == [2] * 5
    # The trace: VRChat at 20 fps, a frame told 12 ms after its contacts' values, steps two frames apart; then a frame missed.
    told = [(k / 20 + 0.012, 'f', k) for k in range(100)]
    sent = [(k / 20 + d / 1e4, 'c', 0) for k in range(100) for d in range(6)]
    moved = [(k / 10 + 0.013, 's', k % 2) for k in range(50)]
    ok &= signal(sorted(told + sent)) == (100, 100, [0, 99, 0, 0]) and steps(sorted(told + moved)) == (2, 2, 100, 100)
    ok &= signal(sorted(told[:50] + told[51:] + sent))[2] == [1, 98, 0, 0]
    with tempfile.TemporaryDirectory() as td:
        (Path(td) / 'trace-1-branch.txt').write_text(''.join(f'{int(t * 1e6)} {k} {v}\n' for t, k, v in sorted(told + sent + moved)))
        size = (Path(td) / 'trace-1-branch.txt').stat().st_size
        (Path(td) / 'events-turn.json').write_text(json.dumps([{'step': s, 'label': 'branch', 'rate': '20', 'page': 'home', 'vrchat_fps': 20, 'trace': [1, 0, size]} for s in ('signal', 'fill')]))
        t = traces(Path(td))
        print('\n'.join(t))
        ok &= len(t) == 8 and '| branch 20 home | 2 | 2 | 100 | 100 |' in t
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
