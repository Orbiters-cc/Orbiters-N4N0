"""One cycle of the turn (hs_live.fills), twice in one app, against a stand-in menu that knows its pages and its field: every press lands
on a page that has it, the films come in the order results, Home, results, and the field holds each query when Search is pressed.
Run: python test_cycle.py"""
import sys
import tempfile
import types
from pathlib import Path

import hs_live

ON = {'home': {'YouTube'}, 'search': {'Search', 'Back', 'Backspace', *'ertyuiop'}, 'results': {'Back'}}


class Menu:
    def __init__(self):
        self.page, self.field, self.films = None, '', []

    def open(self):
        self.page = self.page or 'home'
        return self.page

    def press(self, name):
        assert name in ON[self.page], (name, self.page)
        if name == 'YouTube':
            self.page = 'search'
        elif name == 'Search':
            self.page = 'results'
            self.films.append(self.field)
        elif name == 'Back':
            self.page = 'home' if self.page == 'search' else 'search'
        elif name == 'Backspace':
            self.field = self.field[:-1]
        else:
            self.field += name
        return f"Key('{name}')" if len(name) == 1 else name


hs_live.time = types.SimpleNamespace(**{**vars(hs_live.time), 'sleep': lambda s: None})
clock = iter(range(10 ** 6))
hs_live.time.time = lambda: next(clock) * 0.5
with tempfile.TemporaryDirectory() as d:
    live, menu = object.__new__(hs_live.Live), Menu()
    live.a = types.SimpleNamespace(budget_s=9000, cmd='turn')
    live.out, live.logs, live.record, live.t0 = Path(d), Path(d), [], hs_live.time.monotonic()
    live.keeper = types.SimpleNamespace(sway=lambda: None, still=lambda at=(): None, nudge=lambda: None)
    live.field, live.traces = '', 0
    live.rate = types.SimpleNamespace(start=lambda: None, end=lambda: 20.0)
    live.hand = lambda *a, **k: None
    live.open_menu, live.press, live.close_menu = menu.open, menu.press, lambda: setattr(menu, 'page', None)
    ends = []

    def film(folder, seconds, hz, act, nudges):
        assert (seconds + 1) * hz <= 240, 'more pictures than the probe takes'
        folder.mkdir(parents=True)
        act()
        ends.append((folder.name, menu.page))
        return {'event': 0.0, 'nudges': [], 'vrchat_fps': 20.0, 'frames': 1, 'exit': [0, 0], 'err': ''}
    live.film = film
    live.fills('branch', 'full')
    live.fills('branch', '20')
    pages = [('home', 'home'), ('results', 'results'), ('home-back', 'home'), ('results-b', 'results'), ('home-again', 'home')]
    assert ends == [(f'branch-{r}-{p}', on) for r in ('full', '20') for p, on in pages], ends
    assert menu.films == ['retro', 'retroit'] * 2, menu.films
    assert [r['step'] for r in live.record].count('signal') == 2
print('cycle PASSED')
sys.stdout.flush()
