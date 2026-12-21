"""VRChat's frame rate per run and motion, from the test app's own recorder (SteamVR's compositor frame timing of VRChat, one
`f` record a compositor frame): new frames a second (a frame presented for the first time) over each motion's 8 s slot.
Independent of fpshold.py's reading, which drove the load.

    python vrchat_rate.py --turn <turn folder>      (writes vrchat-rate.json there)
    python vrchat_rate.py self-test
"""
import argparse
import json
import statistics
import sys
from pathlib import Path


def frames(jsonl):
    """[(unix s, presents, app GPU ms)] of the recording's compositor frames."""
    rows = [json.loads(l) for l in Path(jsonl).read_text(encoding='utf-8').splitlines() if l.strip()]
    h = next(r for r in rows if r['k'] == 'h')
    base = h['unix_ms'] / 1000.0 - h['t'] / 1e9
    return [(base + r['t'] / 1e9, r['pr'], r.get('gpu', 0), r.get('cfi', 0), r.get('drop', 0), r.get('rf', 0)) for r in rows if r['k'] == 'f']


def rate(fr, t0, t1):
    w = [f for f in fr if t0 <= f[0] < t1]
    if len(w) < 10:
        return None
    span = w[-1][0] - w[0][0]
    gpu = [f[2] for f in w if f[2] > 0]
    cfi = [f[3] for f in w if len(f) > 3 and f[3] > 0]
    # 2026-12-21 (after launch 5): SteamVR keeps ONE record per VRChat frame, its presents the vsyncs it was shown on. So VRChat's
    # rate is records a second, and the compositor's is the presents a second. The earlier reading (records a second taken for the
    # compositor, frames presented once for VRChat) called a held 20 fps a starved compositor on launches 4 and 5.
    return {'fps': round((len(w) - 1) / span, 1), 'compositor_hz': round(sum(f[1] for f in w[:-1]) / span, 1),
            'vrchat_interval_fps': round(1000 / statistics.median(cfi), 1) if cfi else None,
            'dropped_per_s': round(sum(f[4] for f in w if len(f) > 4) / span, 1),
            'reprojected_share': round(sum(1 for f in w if len(f) > 5 and f[5]) / len(w), 2),
            'vrchat_gpu_ms': round(statistics.median(gpu), 1) if gpu else None}


def table(turn):
    rep = json.loads((turn / 'held-film.json').read_text(encoding='utf-8'))
    out = []
    for r in rep['runs']:
        if 'file' not in r:
            continue
        rec = turn / f"{r['label']}-{r['half']}" / r['file']
        if not rec.is_file():
            continue
        fr = frames(rec)
        for p in r['played']:
            at = r['start_unix'] + 8.0 + 8.0 * p['k']
            m = rate(fr, at, at + 8.0)
            out.append({'label': r['label'], 'motion': p['name'], 'target': p.get('fps_target'), 'controller': p.get('fps_controller'), **(m or {})})
    return out


def self_test():
    # 72 Hz compositor, a game showing each frame 3 times: 24 fps, one record a frame with its 3 presents.
    fr = [(1000 + i / 24, 3, 30.0, 41.7, 0, 0) for i in range(24 * 10)]
    m = rate(fr, 1001, 1009)
    ok = abs(m['fps'] - 24) < 0.5 and abs(m['compositor_hz'] - 72) < 0.5
    print('vrchat_rate self-test', 'PASSED' if ok else 'FAILED', m)
    return 0 if ok else 1


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('cmd', nargs='?', default='table')
    ap.add_argument('--turn')
    a = ap.parse_args()
    if a.cmd == 'self-test':
        return self_test()
    turn = Path(a.turn)
    rows = table(turn)
    (turn / 'vrchat-rate.json').write_text(json.dumps(rows, indent=1), encoding='utf-8')
    for r in rows:
        print(f"{r['label']:>8} {r['motion']:>12}: new frames {r.get('fps')}/s (target {r['target']}), compositor {r.get('compositor_hz')} Hz, "
              f"VRChat interval {r.get('vrchat_interval_fps')} fps, dropped {r.get('dropped_per_s')}/s, reprojected {r.get('reprojected_share')}, "
              f"VRChat GPU {r.get('vrchat_gpu_ms')} ms")
    return 0


if __name__ == '__main__':
    sys.exit(main())
