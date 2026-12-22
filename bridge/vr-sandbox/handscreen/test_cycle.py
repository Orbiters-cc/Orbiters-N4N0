"""One turn's films in one app (hs_live.fills) against a stand-in menu that knows its pages and its field and loses presses: every press
lands on a page that has it, only pages the app's log names are kept, an unheard press is made again at most twice, then the film is void.
Run: python test_cycle.py"""
import json
import sys
import tempfile
import types
from pathlib import Path

import hs_live

ON = {'home': {'YouTube'}, 'search': {'Search', 'Back', 'Backspace', *'ertyuiop'}, 'results': {'Back'}}


class Menu:
    """`deaf(n, name)`: whether the n-th press is not taken. `strays`: presses that land on something else."""

    def __init__(self, logs, deaf=lambda n, name: False, strays=()):
        self.page, self.field, self.films, self.logs, self.n, self.deaf, self.strays = None, '', [], logs, 0, deaf, strays

    def slots(self, wanted):
        with open(self.logs / 'n4n0-pictures.log', 'a', encoding='utf-8') as f:
            f.write(f"2026-12-22T10:00:00Z slots wanted (slot, stream bytes): {wanted}; everyone's lane on\n")

    def open(self):
        self.page = self.page or 'home'
        return self.page + '-quiet-stay'

    def close(self):
        if self.page == 'results':
            self.slots([])
        self.page = None

    def press(self, name):
        self.n += 1
        if self.deaf(self.n, name):
            return None
        if self.n in self.strays:
            return f'right touch press at 1, 2: nothing there on {self.page}-azerty'
        assert name in ON[self.page], (name, self.page)
        said = f"right touch press at 1, 2: {name if len(name) > 1 else repr(name).join(['Key(', ')'])} on {self.page}-azerty"
        if name == 'YouTube':
            self.page = 'search'
        elif name == 'Search':
            self.page = 'results'
            self.films.append(self.field)
            self.slots([(k, 640) for k in range(5)])
        elif name == 'Backspace':
            self.field = self.field[:-1]
        else:
            self.field += name
        return said


hs_live.time = types.SimpleNamespace(**{**vars(hs_live.time), 'sleep': lambda s: None})
clock = iter(range(10 ** 6))
hs_live.time.time = lambda: next(clock) * 0.5


def cycle(*runs, **how):
    with tempfile.TemporaryDirectory() as d:
        live, menu = object.__new__(hs_live.Live), Menu(Path(d), **how)
        live.a = types.SimpleNamespace(budget_s=9000, cmd='turn')
        live.out, live.logs, live.record, live.t0 = Path(d), Path(d), [], hs_live.time.monotonic()
        live.keeper = types.SimpleNamespace(sway=lambda: None, still=lambda at=(): None, nudge=lambda: None)
        live.field, live.traces = '', 0
        live.rate = types.SimpleNamespace(start=lambda: None, end=lambda: 20.0)
        live.hand, live.capture = lambda *a, **k: None, lambda name: None
        live.open_menu, live.press, live.close_menu = menu.open, menu.press, menu.close
        ends = []

        def film(folder, seconds, hz, act, nudges):
            assert (seconds + 1) * hz <= 240, 'more pictures than the probe takes'
            folder.mkdir(parents=True)
            act()
            ends.append((folder.name, menu.page))
            return {'event': 0.0, 'nudges': [], 'vrchat_fps': 20.0, 'frames': 1, 'exit': [0, 0], 'err': ''}
        live.film = film
        for label, rate in runs:
            live.fills(label, rate)
        voids = {f.parent.name: json.loads(f.read_text())['void'] for f in Path(d).glob('fill/*/meta.json')}
        return menu, live.record, ends, voids


runs = [('main', 'full'), ('main', '20'), ('branch', '20'), ('branch', 'full')]
menu, record, ends, voids = cycle(*runs)
assert ends == [(f'{l}-{r}-{p}-{n}', on) for l, r in runs for n in (1, 2, 3) for p, on in (('home-again', 'home'), ('results', 'results'))], ends
assert menu.films == ['retro'] * 16 and not any(voids.values()), (menu.films, voids)
assert [r['step'] for r in record].count('signal') == 1

# Every third press not taken: made again, and every film is of its page.
menu, record, ends, voids = cycle(*runs, deaf=lambda n, name: n % 3 == 0)
assert len(voids) == 24 and not any(voids.values()) and menu.films == ['retro'] * 16, (voids, menu.films)

# Search never taken: three presses each time, and its films are void.
menu, record, ends, voids = cycle(('main', 'full'), deaf=lambda n, name: name == 'Search')
assert all(bool(v) == ('results' in k) for k, v in voids.items()) and len(voids) == 6, voids
assert menu.n == 4 * (1 + 3) + 5, menu.n

# A press that lands elsewhere: that film is not made, the next begins again from Home with the field emptied.
menu, record, ends, voids = cycle(('main', 'full'), strays=(8,))
assert len([r for r in record if r.get('void')]) == 1 and menu.films == ['retro'] * 3 and len(voids) == 5, (record, menu.films, voids)
print('cycle PASSED')
sys.stdout.flush()
