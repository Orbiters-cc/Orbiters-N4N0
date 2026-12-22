"""The turn's first step, against stand-ins (no sandbox): both apps must open N4N0's menu on the avatar's screen, else nothing else runs.
Run: python test_prove.py"""
import sys
import tempfile
import types
from pathlib import Path

import hs_live


def turn(opens, held_not=None):
    """`opens`: per app, whether its menu opens on the avatar's screen; `held_not`: a rate VRChat is not held at. The steps run and the turn's exit code."""
    with tempfile.TemporaryDirectory() as d:
        live, steps, app = object.__new__(hs_live.Live), [], {}
        live.a = types.SimpleNamespace(main='main', branch='branch', plan='main:full,branch:20,main:player', budget_s=900, cmd='turn')
        live.out, live.logs, live.record = Path(d), Path(d), []
        live.keeper = types.SimpleNamespace(sway=lambda: None, off=lambda: None, stop=types.SimpleNamespace(set=lambda: None))
        live.t0 = hs_live.time.monotonic()
        live.switch = lambda exe: (app.update(now=exe), steps.append(f'switch {exe}'))
        live.open_menu = lambda: 'Home' if opens[app['now']] else None
        live.value = lambda name: opens[app['now']]
        live.capture = lambda name: name
        live.hands_away = live.close_menu = lambda: None
        live.set_rate = lambda rate: setattr(live, 'rate_fine', rate != held_not)
        live.keep_trace = lambda: None
        live.fills = lambda label, rate: steps.append(f'fill {label} {rate}')
        live.player = lambda label: steps.append(f'player {label}')
        return live.turn(), steps


hs_live.time = types.SimpleNamespace(**{**vars(hs_live.time), 'sleep': lambda s: None})
hs_live.subprocess = types.SimpleNamespace(**{**vars(hs_live.subprocess), 'Popen': lambda *a, **k: types.SimpleNamespace(poll=lambda: None, wait=lambda t: 0)})
hs_live.param = lambda *a, **k: None
hs_live.Rate = lambda: None     # the real one joins a running SteamVR
assert turn({'main': True, 'branch': True}) == (0, ['switch branch', 'switch main', 'fill main full', 'switch branch', 'fill branch 20', 'switch main', 'player main'])
assert turn({'main': True, 'branch': True}, '20') == (0, ['switch branch', 'switch main', 'fill main full', 'switch branch', 'switch main', 'player main'])
assert turn({'main': True, 'branch': False}) == (3, ['switch branch'])
assert turn({'main': False, 'branch': True}) == (3, ['switch branch', 'switch main'])
print('prove PASSED')
sys.stdout.flush()
