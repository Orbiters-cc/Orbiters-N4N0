"""Part 3 without the avatar change: the player held, let go, taken again on the same avatar, filmed. After hs_live.py, same lease.

    python hs_regrab.py --owner O --out T/regrab --main <exe> --branch <exe> --budget-s 420
"""
import argparse, json, os, sys, time
from pathlib import Path
import hs_live as hs


class Again(hs.Live):
    def prove(self, exes):
        return True

    def player(self, label):
        hs.param('N4N0/Menu', False)
        hs.param('N4N0/Screen/Replace', False)
        at0 = self.size('vr-test.log')
        try:
            line = self.play_video()
            if not line:
                self.capture(f'player-none-{label}')
                return
            self.grab(line, f'{label}-first', pictures=False)
            time.sleep(8)      # held still long enough for the place to be kept
            self.capture(f'{label}-held')
            self.grip('left', 0)
            self.hands_away()
            time.sleep(3)
            self.capture(f'{label}-let-go')

            def again():
                t = time.perf_counter()
                self.grab(line, f'{label}-again', pictures=False)
                return t
            m = self.film(self.out / 'place' / label, 14.0, 12, again, [])
            (self.out / 'place' / label / 'meta.json').write_text(json.dumps(m, indent=1), encoding='utf-8')
        finally:
            self.grip('left', 0)
            rows = [l for l in self.lines('vr-test.log', at0) if 'hand player:' in l]
            (self.out / f'player-{label}.txt').write_text('\n'.join(rows), encoding='utf-8')
            self.inlet('hand close')
            time.sleep(1)


if __name__ == '__main__':
    p = argparse.ArgumentParser()
    for k in ('owner', 'out', 'main', 'branch'):
        p.add_argument('--' + k, required=True)
    p.add_argument('--budget-s', type=int, default=420)
    p.add_argument('--plan', default='branch:player,main:player')
    a = p.parse_args()
    a.cmd = 'regrab'
    (Path(a.out) / 'shots').mkdir(parents=True, exist_ok=True)
    code = Again(a).turn()
    sys.stdout.flush()
    os._exit(code or 0)
