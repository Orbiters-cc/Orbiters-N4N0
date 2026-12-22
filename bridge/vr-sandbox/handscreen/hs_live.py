"""The hand-screen turn, driven by one process (batch 1230, rewritten 2026-12-21 for nightly.31): the owner's screen filmed
while it fills, main against the branch, VRChat unloaded and held near 20 fps, then the hand player's kept place.

    python hs_live.py dry   --owner O --out T --app <exe>        (SteamVR only: nudges keep the headset worn, film, app's port)
    python hs_live.py turn  --owner O --out T --main <exe> --branch <exe> --budget-s 1200 [--plan ...]   (after preflight READY)
    (scoring and sheets: hs_score.py)

The turn starts by proving that N4N0's menu opens on the avatar's screen in both apps (`prove`), and stops there if it does not: on
2026-12-22 a whole turn filmed an empty view.

What the earlier plan (hs_turn.py) had wrong, found offline before any launch: the avatar's screen is off by default in VR
(`N4N0/Screen/Replace` false on the test avatars), the app's page counts are in logs/n4n0-screen.log, a head held still is read as a
headset taken off after 10 s, the player's handles are at its two short edges (not its middle), `preflight.step_avatar` stops
the app, and M3 edge marks has no player (its loss closes the video). The finger's presses go straight to the test app's own
OSC port, as VRChat's parameters do, because VRChat's contact receivers own those values inside VRChat.
"""
import argparse, json, math, re, socket, struct, subprocess, sys, threading, time, types
from pathlib import Path

HERE = Path(__file__).resolve().parent
H = HERE.parent
for d in ('sandbox-preflight', 'camera-held', 'translate'):
    sys.path.insert(0, str(H / d))
STOP = Path(r'C:\Users\Enzo\.orbiters-build\STOP')
HEAD = [0.0, 1.65, 0.0]
AVATAR, OTHER = 'SDK: PlayerB1217', 'SDK: B1216 player N4N0'     # both carry N4N0's screen and the player
# As that morning's pictures showed the list (three a row, by name): OTHER on its first page, AVATAR three scrolls down; the row
# "SDK Test Avatars" takes a click only 0.052 under its read name.
WEAR = {AVATAR: {'blind': 3}, OTHER: {'tile': r'\b[B8]?1216\b.{0,3}play'}}
SDK_LOWER = 0.052
W, HT, PW, PH, M = 0.48, 0.27, 1024, 576, 0.05
RECEIVERS = [(-W / 2 - M, HT / 2 + M, 0), (W / 2 + M, HT / 2 + M, 0), (0, -HT / 2 - M, 0), (0, 0, 0.15)]
# The letters: the keyboard's first row, the same places on QWERTY and AZERTY. Backspace: on AZERTY, 784 wide or less on QWERTY.
TARGETS = {'YouTube': (188, 266), 'Search': (908, 52), 'Back': (60, 52), 'Backspace': (900, 466),
           **{c: (80 + 96 * i, 346) for i, c in enumerate('  ertyuiop') if c != ' '}}
QUERY = 'retro'       # one page of results, the same in every film
REPS = 3
AGAIN = 2       # a press the app did not take is made again this often
FPS_20 = (15.0, 25.0)       # a film counts as "20" only when VRChat ran at this during it
FILM = Path(r'C:\Users\Enzo\.orbiters-build\vr-sandbox\film-probe-fast.exe')     # build-film-fast.ps1
NUDGE_M, NUDGE_DEG, NUDGE_S = 0.02, 4.0, 0.4


def say(*a):
    print(time.strftime('%H:%M:%S'), *a, flush=True)


# ---- OSC ----
def _pad(b):
    return b + b'\0' * (4 - len(b) % 4)


def message(address, v):
    a = _pad(address.encode())
    if isinstance(v, bool):
        return a + _pad(b',T' if v else b',F')
    if isinstance(v, int):
        return a + _pad(b',i') + struct.pack('>i', v)
    return a + _pad(b',f') + struct.pack('>f', float(v))


def bundle(ms):
    return b'#bundle\0' + struct.pack('>Q', 1) + b''.join(struct.pack('>i', len(m)) + m for m in ms)


P = '/avatar/parameters/'
SOCK = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)


def param(name, v, port=9000):
    SOCK.sendto(message(P + name, v), ('127.0.0.1', port))


def proximities(at, reach, sender):
    return [max(0.0, min(1.0, 1 - (math.dist(at, r) - sender) / reach)) for r in RECEIVERS]


def finger(px, py, reach, sender, aim):
    """The frames of one press, 30 a second: in from 6 cm to 4 mm, held, out (as the recipe checked by the app's own reader)."""
    x, y = px / PW * W - W / 2, HT / 2 - py / PH * HT
    zs = [-0.06 + 0.056 * i / 11 for i in range(12)] + [-0.004] * 6 + [-0.004 - 0.056 * i / 11 for i in range(12)]
    return [(proximities((x, y, z), reach, sender), proximities((x, y, z - aim), reach, sender)) for z in zs]


# ---- the head: kept worn ----
class Keeper:
    """Holds the head at its base pose: swaying (1 cm, 2 deg) between films, still in a film but for one short nudge when told."""

    def __init__(self, call):
        self.call, self.mode, self.pitch, self.nudges, self.due = call, 'sway', 0.0, [], []
        self.stop = threading.Event()
        threading.Thread(target=self.run, daemon=True).start()

    def q(self, deg):
        h = math.radians(deg) / 2
        return [math.cos(h), math.sin(h), 0.0, 0.0]

    def put(self, dx=0.0, deg=0.0):
        self.call(action='pose', device='head', position=[HEAD[0] + dx, HEAD[1], HEAD[2]], rotation=self.q(self.pitch + deg), duration_s=0)

    def nudge(self):
        t0 = time.perf_counter()
        while (time.perf_counter() - t0) / NUDGE_S < 1:
            s = math.sin(math.pi * (time.perf_counter() - t0) / NUDGE_S)
            self.put(NUDGE_M * s, NUDGE_DEG * s)
            time.sleep(0.02)
        self.put()
        self.nudges.append((t0, time.perf_counter()))

    def run(self):
        import held_turn as ht
        last = None
        while not self.stop.is_set():
            try:
                now = time.perf_counter()
                mode = self.mode
                if mode == 'sway':
                    p, q = ht.swayed(HEAD, self.q(self.pitch), now)
                    self.call(action='pose', device='head', position=p, rotation=q, duration_s=0)
                elif mode == 'still':
                    if last != 'still':
                        self.put()
                    if self.due and now >= self.due[0]:
                        self.due = self.due[1:]
                        self.nudge()
                last = mode
            except Exception as e:
                say('keeper', repr(e)[:160])
                time.sleep(0.5)
            time.sleep(0.05 if self.mode == 'sway' else 0.01)

    def still(self, at=()):
        self.due = sorted(at)
        self.mode = 'still'

    def sway(self):
        self.due, self.mode = [], 'sway'

    def off(self):
        self.due, self.mode = [], 'off'
        time.sleep(0.2)


class Rate:
    """VRChat's own frame rate over a span, from SteamVR's compositor timings (one record a VRChat frame)."""

    def __init__(self):
        import activity as av
        self.p = av.Activity().compositor()
        self.seen, self.on = {}, False
        threading.Thread(target=self.run, daemon=True).start()

    def run(self):
        while True:
            if self.on:
                for t in self.p.timings():
                    self.seen[t[1]] = t[0]
            time.sleep(1.0)

    def start(self):
        self.seen, self.on = {}, True

    def end(self):
        self.on = False
        v = sorted(dict(self.seen).values())
        return round((len(v) - 1) / (v[-1] - v[0]), 1) if len(v) > 5 and v[-1] > v[0] else None


class Lost(Exception):
    """A press was not taken where it should be: the menu is on another page than the plan's."""


class Live:
    def __init__(self, a):
        import preflight, held_turn as ht
        self.a, self.pf, self.owner, self.out = a, preflight, a.owner, Path(a.out)
        holder = (((preflight.status() or {}).get('lease') or {}).get('holder') or {}).get('owner')
        if holder != a.owner:
            raise SystemExit(f'{a.owner} holds no sandbox turn (holder: {holder})')
        ht.OWNER = a.owner
        self.call = ht.Fast(a.owner)
        self.keeper = Keeper(self.call)
        self.t0, self.port, self.logs, self.app = time.monotonic(), None, None, None
        self.field, self.traces, self.app_label = '', 0, None
        self.record = []

    def left(self):
        return -1 if STOP.exists() else self.a.budget_s - (time.monotonic() - self.t0)

    def note(self, **k):
        self.record.append({'utc': time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime()), **k})
        (self.out / f'events-{self.a.cmd}.json').write_text(json.dumps(self.record, indent=1), encoding='utf-8')
        say(json.dumps(k)[:420])

    def value(self, name):
        st = self.pf.status()
        node, _ = self.pf.oscquery(st['vrchat']['pid'], P + name)
        v = (node or {}).get('VALUE')
        return v[0] if v else None

    def hand(self, side, p, secs=0.3, pitch=0.0):
        self.call(action='pose', device=side, position=list(p), rotation=self.keeper.q(pitch), duration_s=secs)

    def hands_away(self):
        self.hand('left', (-0.35, 0.8, 0.25))
        self.hand('right', (0.35, 0.8, 0.25))

    def grip(self, side, v):
        self.call(action='input', device=side, input='grip', value=float(v))

    def quick(self):
        self.pf.call(self.owner, {'action': 'menu', 'device': 'left', 'menu': 'quick'})

    def lines(self, file, start=0):
        f = self.logs / file
        return f.read_bytes()[start:].decode('utf-8', 'replace').splitlines() if f.exists() else []

    def size(self, file):
        f = self.logs / file
        return f.stat().st_size if f.exists() else 0

    def app_pids(self, exe):
        """Every process of `exe`: the app and its window child share the program, and only one of them holds the OSC port
        (2026-12-22: the first one listed was the other, and no port was found)."""
        import psutil
        return [p.pid for p in psutil.process_iter(['name', 'exe']) if p.info['exe'] and Path(p.info['exe']) == Path(exe)]

    def find_port(self, exe, seconds):
        import oscannounce
        end = time.time() + seconds
        while time.time() < end:
            for pid in self.app_pids(exe):
                s = oscannounce.app_services(pid)
                if s:
                    return s[0]
            time.sleep(0.5)
        return None

    def switch(self, exe):
        """The test app of `exe`, on, its panels allowed, its own OSC port found, the avatar's screen on (`Replace`)."""
        st = self.pf.status()
        if ((st.get('lease') or {}).get('holder') or {}).get('app'):
            self.pf.call(self.owner, {'action': 'app_stop'}, timeout=95)
            time.sleep(1.5)
        self.keep_trace()
        param('N4N0/Screen/Replace', True)
        self.pf.DEADLINE[0] = time.monotonic() + 100
        self.pf.step_app(types.SimpleNamespace(exe=str(exe), owner=self.owner, logs=None))
        self.app, self.logs = Path(exe), Path(exe).parent / 'logs'
        self.field, self.app_label = '', Path(exe).parent.name.rsplit('-', 1)[-1]
        self.port = self.find_port(exe, 12)
        param('N4N0/Screen/Replace', True)
        time.sleep(4)     # the app settles 2 s after it reads the avatar
        self.note(step='app', exe=Path(exe).parent.name, osc_port=self.port, replace=self.value('N4N0/Screen/Replace'), version=self.value('N4N0/Screen/Version'))

    def keep_trace(self):
        """The last app's trace of its steps beside VRChat's frames, which the next start writes over."""
        f = self.logs and self.logs / 'n4n0-screen-trace.txt'
        if f and f.exists():
            self.traces += 1
            try:
                (self.out / f'trace-{self.traces}-{self.app_label}.txt').write_bytes(f.read_bytes())
                f.unlink()
            except OSError as e:
                self.note(step='trace', error=str(e)[:200])

    # ---- the menu on the avatar's screen ----
    def open_menu(self):
        at = self.size('n4n0-pointer.log')
        param('N4N0/Menu', True)
        end = time.time() + 6
        while time.time() < end:
            for l in self.lines('n4n0-pointer.log', at):
                m = re.search(r"menu open on (.+?): .*reach ([\d.]+), sender ([\d.]+), aim ([\d.]+)", l)
                if m:
                    self.geometry = tuple(float(x) for x in m.groups()[1:])
                    return m.group(1)
            time.sleep(0.05)
        return None

    def close_menu(self):
        param('N4N0/Menu', False)

    def press(self, name):
        """One press of the right index at the target; returns what the app says it pressed."""
        at = self.size('n4n0-pointer.log')
        due = time.perf_counter()
        for tip, aim in finger(*TARGETS[name], *self.geometry):
            SOCK.sendto(bundle([message(f'{P}N4N0/Screen/Touch/R{i}', v) for i, v in enumerate(tip)] +
                               [message(f'{P}N4N0/Screen/Aim/R{i}', v) for i, v in enumerate(aim)]), ('127.0.0.1', self.port))
            due += 1 / 30
            time.sleep(max(0, due - time.perf_counter()))
        SOCK.sendto(bundle([message(f'{P}N4N0/Screen/{k}/R{i}', 0.0) for k in ('Touch', 'Aim') for i in range(4)]), ('127.0.0.1', self.port))
        time.sleep(0.4)
        said = [l[21:] for l in self.lines('n4n0-pointer.log', at) if ' press at ' in l]
        return said[-1] if said else None

    @staticmethod
    def taken(name, said):
        """Whether the app's log says that `name` was pressed on the page that has it."""
        want = f"Key('{name}')" if len(name) == 1 else name
        page = 'home' if name == 'YouTube' else 'search'
        return bool(re.search(rf": {re.escape(want)} on {page}", said or ''))

    # ---- films ----
    def film(self, folder, seconds, hz, act, nudges):
        """Films `seconds` after `act`'s event (and 1 s before). `nudges`: seconds after the event the head moves a moment."""
        from translate_turn import qpc_minus_perf
        folder.mkdir(parents=True, exist_ok=True)
        dur = seconds + 1.0
        box = {}
        self.keeper.still()

        def go(_):
            box['off'] = qpc_minus_perf()
            self.rate.start()
            time.sleep(1.0)
            box['event'] = act()
            if nudges:
                self.keeper.due = [box['event'] + n for n in nudges]
        self.keeper.nudges.clear()
        r = self.pf.run_probe([str(FILM), str(folder / 'f'), str(min(240, int(dur * hz))), f'{dur:.2f}', '4', 'left', '92'],
                              self.pf.child_env(self.owner), folder / 'probe', dur + 60, ready=go)
        fps = self.rate.end()
        s = self.pf.run_probe([str(FILM), str(folder / 's'), '3', '0.4', '1', 'left', '95'], self.pf.child_env(self.owner), folder / 'probe-s', 60)
        self.keeper.sway()
        off = box['off']
        return {'event': box['event'] + off, 'nudges': [(a + off, b + off) for a, b in self.keeper.nudges], 'vrchat_fps': fps,
                'frames': len(list(folder.glob('f-*-left.jpg'))), 'exit': [r.returncode, s.returncode], 'err': (r.stderr or '')[:200]}

    @staticmethod
    def void(page, more, pictures):
        """Why the app's own log does not say that this film is of `page`; None when it does (2026-12-22: five of eight results'
        films were of other pages)."""
        if page.startswith('home'):
            opened = (more.get('opened') or [None])[-1] or ''
            return None if opened.startswith('home') else f'the menu opened on {opened or "nothing"}'
        said = (more.get('pressed') or [None])[-1]
        if not Live.taken('Search', said):
            return f'Search was not pressed: {said}'
        slots = [len(re.findall(r'\(\d+, \d+\)', l)) for l in pictures if 'slots wanted' in l]
        return None if 5 in slots else f"no page of five results came up: its pictures {slots}"

    def filmed(self, label, rate, page, rep, seconds, hz, act, **more):
        """One film of a page coming up, with what the app logged and traced meanwhile."""
        folder = self.out / 'fill' / f'{label}-{rate}-{page}-{rep}'
        pictures = self.size('n4n0-pictures.log')
        at, trace = self.size('n4n0-screen.log'), self.size('n4n0-screen-trace.txt')
        m = self.film(folder, seconds, hz, act, [n for n in (5.6, 11.2, 16.8) if n < seconds - 0.5])
        fps = m['vrchat_fps']
        void = self.void(page, more, self.lines('n4n0-pictures.log', pictures))
        m.update(label=label, rate=rate, page=page, rep=rep, void=void, log=self.lines('n4n0-screen.log', at), trace=[self.traces + 1, trace, self.size('n4n0-screen-trace.txt')],
                 rate_ok=rate != '20' or bool(fps and FPS_20[0] <= fps <= FPS_20[1]), **more)
        (folder / 'meta.json').write_text(json.dumps(m, indent=1), encoding='utf-8')
        self.note(step='fill', **{k: m[k] for k in ('label', 'rate', 'page', 'rep', 'void', 'vrchat_fps', 'rate_ok', 'frames', 'log', *more)})
        return m

    def home(self, label, rate, rep):
        """The menu closed, then opened: Home comes up again."""
        self.close_menu()
        time.sleep(2.2)
        self.keeper.still()
        time.sleep(0.8)
        opened = []

        def act():
            t = time.perf_counter()
            opened.append(self.open_menu())
            return t
        self.filmed(label, rate, 'home-again', rep, 8.0, 15, act, opened=opened)
        return opened[0]

    def pressed(self, *names):
        """Each pressed, again (at most twice) if the app did not take it; what it said. The head is still while a finger presses:
        swaying, VRChat sends its own contacts' values between ours, and half the presses of 2026-12-22 11:00 were lost. It moves a
        moment between two. A press that lands elsewhere ends the page: its film would be of another."""
        said = []
        for n in names:
            self.keeper.nudge()
            time.sleep(0.3)
            for _ in range(1 + AGAIN):
                said.append(self.press(n))
                if said[-1]:
                    break
            if not self.taken(n, said[-1]):
                raise Lost(f'{n}: {said[-1]}')
        return said

    def touch(self, name, said):
        """The press a film starts from: the moment the finger reached the face, of the press the app took."""
        for _ in range(1 + AGAIN):
            t = time.perf_counter()
            said.append(self.press(name))
            if said[-1]:       # taken elsewhere: another press would only go further astray
                break
        return t + 11 / 30

    def typed(self):
        """From Home: YouTube, and the query in its field (which keeps the last one)."""
        self.keeper.still()
        same = 0
        while same < min(len(QUERY), len(self.field)) and QUERY[same] == self.field[same]:
            same += 1
        said = self.pressed('YouTube', *['Backspace'] * (len(self.field) - same), *QUERY[same:])
        self.field = QUERY
        return said

    def results(self, label, rate, rep):
        """From Home: the query, then the film from Search's press."""
        said = self.typed()
        self.filmed(label, rate, 'results', rep, 21.0 if rate == '20' else 15.0, 10, lambda: self.touch('Search', said), pressed=said)

    def signal(self, label, rate):
        """The right hand sways beside the open menu, so the avatar's contacts change every frame VRChat draws: do SteamVR's frames of
        VRChat (the app's trace, `f`) come one for each of those (`c`)? Eight seconds."""
        self.keeper.sway()
        self.open_menu()
        time.sleep(1.0)
        at = self.size('n4n0-screen-trace.txt')
        self.rate.start()
        end, side = time.time() + 8, 1
        while time.time() < end:
            self.hand('right', (0.30 + 0.05 * side, 1.15, -0.10), 0.7)
            time.sleep(0.7)
            side = -side
        fps = self.rate.end()
        self.hands_away()
        self.note(step='signal', label=label, rate=rate, vrchat_fps=fps, trace=[self.traces + 1, at, self.size('n4n0-screen-trace.txt')])

    def set_rate(self, rate):
        import fpshold
        target = 0 if rate == 'full' else float(rate)
        if getattr(self, 'rate_now', None) == rate:
            return
        self.rate_now = rate
        self.target.write_text(str(target), encoding='utf-8')
        since, end = time.time(), time.time() + (6 if not target else 100)
        while time.time() < end and self.left() > 0:
            if target and fpshold.settled(self.fpslog, target, since, tol=0.2):
                break
            time.sleep(1.5)
        self.rate_fine = not target or fpshold.settled(self.fpslog, target, since, tol=0.2)
        self.note(step='rate', rate=rate, settled=self.rate_fine, took=round(time.time() - since), last=self.fpslog.read_text(encoding='utf-8').splitlines()[-3:])

    def fills(self, label, rate):
        """The same in both apps: the results once unfilmed, so that every film comes after the same page, then REPS times Home
        reopened and the results. What goes wrong in one is noted and the next begins with the menu closed."""
        self.keeper.pitch = 0.0
        self.hands_away()
        self.close_menu()
        time.sleep(2.2)
        try:
            if self.open_menu() is None:
                raise Lost('the menu did not open')
            time.sleep(1.5)
            self.touch('Search', self.typed())
            time.sleep(6)
        except Lost as e:
            self.field = '?' * 8     # what it holds is not known: emptied first
            self.note(step='warm-up', label=label, rate=rate, lost=str(e))
        for rep in range(1, REPS + 1):
            if self.left() < 60:
                self.note(step='skipped', what=f'{label}:{rate}:{rep}', why='no time left')
                break
            try:
                if self.home(label, rate, rep) is None:
                    self.capture(f'no-menu-{label}-{rate}-{rep}')
                    raise Lost("the menu did not open on the avatar's screen")
                self.results(label, rate, rep)
            except Lost as e:
                self.field = '?' * 8
                self.note(step='fill', label=label, rate=rate, page='results', rep=rep, void=str(e))
        if label == 'branch' and rate == '20' and self.left() > 40:
            self.signal(label, rate)
        self.keeper.sway()
        self.close_menu()

    def capture(self, name):
        import held_turn as ht
        r = ht.capture(self.out / 'shots', name)
        say('shot', r[0] or r[1])
        return r[0]

    def prove(self, exes):
        """Each app opens N4N0's menu on the avatar's screen: the app says so and VRChat holds it open. False at the first that does
        not, with a picture; nothing else of the turn means anything then."""
        for label in ('branch', 'main'):     # main last: the plan starts with it
            self.switch(exes[label])
            self.hands_away()
            self.keeper.sway()
            page = self.open_menu()
            if not page:     # the app takes a press in an avatar's first 2 s for the avatar's own default: one more, later
                self.close_menu()
                time.sleep(3)
                page = self.open_menu()
            time.sleep(1.5)
            opened, shot = self.value('N4N0/Screen/Open'), self.capture(f'proof-{label}')
            self.close_menu()
            ok = bool(page and opened)
            self.note(step='proof', label=label, page=page, screen_open=opened, ok=ok, shot=str(shot))
            if not ok:
                return False
            time.sleep(2.2)
        return True

    # ---- the hand player ----
    def inlet(self, s):
        SOCK.sendto(s.encode(), ('127.0.0.1', 47632))

    def wake(self, pitch):
        self.keeper.pitch = pitch
        self.keeper.sway()

    def wait_line(self, at, needle, seconds):
        end = time.time() + seconds
        while time.time() < end:
            hit = [l for l in self.lines('vr-test.log', at) if re.search(needle, l)]
            if hit:
                return hit[-1]
            time.sleep(0.1)
        return None

    def play_video(self):
        at = self.size('vr-test.log')
        self.wake(-18)
        self.hand('left', (-0.25, 1.2, -0.35))
        self.hand('right', (0.25, 1.2, -0.35))
        time.sleep(0.8)
        self.quick()
        time.sleep(1.8)
        self.inlet('Page(YouTube)')
        time.sleep(1.8)
        self.inlet('type big buck bunny')
        time.sleep(5.5)
        self.capture(f'player-search-{self.app.parent.name}')
        self.inlet('VideoPlay(1)')
        time.sleep(3.5)
        self.quick()
        time.sleep(1.5)
        line = self.wait_line(at, r'hand player: over its screen', 15)
        self.note(step='player', open=self.value('N4N0/Player/Open'), line=line,
                  presses=[l[21:150] for l in self.lines('vr-test.log', at) if 'sandbox press' in l])
        return line

    def grab(self, line, tag, pictures=True):
        """The left hand to the screen's left edge (its handle), grip, then the hand a little lower; the grip stays."""
        m = re.search(r'over its screen \((-?[\d.]+), (-?[\d.]+), (-?[\d.]+)\)', line or '')
        x, y, z = (float(v) for v in m.groups()) if m else (0.0, 1.5, -0.4)
        self.keeper.pitch = -10.0
        at = self.size('vr-test.log')
        self.grip('left', 0)
        self.hand('left', (x - 0.31, y - 0.05, z), 0.5)
        self.keeper.still()
        time.sleep(1.5)
        if pictures:
            self.capture(f'{tag}-at-edge')
        t = time.time()
        self.grip('left', 1)
        time.sleep(1.2)
        held = self.value('N4N0/Player/HeldLeft')
        self.hand('left', (x - 0.33, y - 0.12, z + 0.05), 0.8)
        now = time.perf_counter()
        self.keeper.still([now + 5, now + 11, now + 17])
        if pictures:
            time.sleep(1.0)
            self.capture(f'{tag}-held')
        self.note(step='grab', tag=tag, held=held, grip_unix=round(t, 2), held_after_move=self.value('N4N0/Player/HeldLeft'))
        return at, held

    def wear(self, name):
        """The avatar by the menu path with the app running (preflight.step_avatar would stop it). True once VRChat wears it."""
        import psutil
        pf = self.pf
        self.keeper.off()
        pid = pf.status()['vrchat']['pid']
        made = psutil.Process(pid).create_time()
        hq = pf.qmul([1.0, 0, 0, 0], pf.pitch_q(-35))
        t = time.time()
        folder = self.out / 'shots' / 'wear'
        folder.mkdir(parents=True, exist_ok=True)
        for n in (1, 2):
            try:
                pf.wear.wear(pf.call, self.owner, folder, name, say, hq, pf.LEFT, pf.RIGHT, pf.HEAD, until=time.monotonic() + 150, create_time=made,
                             sdk_lower=SDK_LOWER, top=6, **WEAR.get(name, {}))
            except Exception as e:
                self.note(step='wear', avatar=name, attempt=n, error=str(e)[:300])
            ok = False
            for _ in range(5):
                ok, why = pf.wear.worn(pf.oscquery, pid, made, name)
                if ok:
                    break
                time.sleep(1.2)
            if ok:
                worn_at = time.time()
                try:
                    pf.menus_by_picture(types.SimpleNamespace(owner=self.owner))
                except Exception as e:
                    self.note(step='wear', menus=str(e)[:200])
                self.keeper.sway()
                self.note(step='wear', avatar=name, seconds=round(worn_at - t), worn=str(why)[:200])
                return True
            if self.left() < 130:
                break
            try:
                pf.menus_by_picture(types.SimpleNamespace(owner=self.owner))
            except Exception as e:
                self.note(step='wear', menus=str(e)[:200])
        self.keeper.sway()
        self.note(step='wear', avatar=name, seconds=round(time.time() - t), worn=False)
        return False

    def player(self, label):
        param('N4N0/Menu', False)
        param('N4N0/Screen/Replace', False)       # the press inlet works on the overlay's Quick Menu pages
        at0 = self.size('vr-test.log')
        try:
            line = self.play_video()
            if not line:
                self.capture(f'player-none-{label}')
                return
            at, _ = self.grab(line, f'{label}-first')
            kept = self.wait_line(at, r'its place on the left hand kept', 20 if label != 'main' else 8)
            self.note(step='kept', label=label, line=kept)
            if self.left() < 190:
                self.note(step='player', problem='no time left for the avatar changes')
                return
            for name in (OTHER, AVATAR):
                at = self.size('vr-test.log')
                if not self.wear(name):
                    return
            self.wake(-10)
            line = self.wait_line(at, r'hand player: over its screen', 12)
            self.capture(f'{label}-back')

            def again():
                t = time.perf_counter()
                self.grab(line, f'{label}-again', pictures=False)
                return t
            m = self.film(self.out / 'place' / label, 14.0, 12, again, [])
            (self.out / 'place' / label / 'meta.json').write_text(json.dumps(m, indent=1), encoding='utf-8')
        finally:
            self.grip('left', 0)
            rows = [l for l in self.lines('vr-test.log', at0) if 'hand player:' in l and 'window' not in l]
            (self.out / f'player-{label}.txt').write_text('\n'.join(rows), encoding='utf-8')
            self.note(step='player', label=label, lines=[r for r in rows if re.search('kept|again|over its|not seen|visible', r)][-14:])
            self.inlet('hand close')
            time.sleep(1.0)

    def turn(self):
        a = self.a
        self.target, self.fpslog, stop = self.out / 'fps-target', self.out / 'fps.jsonl', self.out / 'fps.stop'
        self.target.write_text('0', encoding='utf-8')
        self.rate_now, self.rate_fine = 'full', True
        self.rate = Rate()
        load = subprocess.Popen([sys.executable, str(H / 'camera-held' / 'fpshold.py'), 'run', '--target-file', str(self.target), '--log', str(self.fpslog),
                                 '--stop-file', str(stop), '--seconds', str(a.budget_s + 60)], stdout=open(self.out / 'fpshold.out', 'w'), stderr=subprocess.STDOUT,
                                creationflags=subprocess.CREATE_NO_WINDOW)
        time.sleep(1.5)
        if load.poll() is not None:       # 2026-12-22: its program was missing, and every "20" film ran at full rate
            print('turn STOPPED: the GPU load did not start, see fpshold.out', flush=True)
            return 3
        exes, now = {'main': a.main, 'branch': a.branch}, None
        proven = False
        try:
            proven = self.prove(exes)
            if not proven:
                a.plan = ''
            now = 'main' if proven else None
            for step in filter(None, a.plan.split(',')):
                label, what = step.split(':')
                if self.left() < (250 if what == 'player' else 100):
                    self.note(step='skipped', what=step, why='no time left')
                    continue
                try:
                    if now != label:
                        now = None
                        self.switch(exes[label])
                        now = label
                    self.set_rate('full' if what == 'player' else what)
                    if not self.rate_fine:      # films at another rate than their name says are worth nothing (2026-12-22)
                        self.note(step='skipped', what=step, why='VRChat was not held at the rate')
                        self.rate_now = None
                        continue
                    self.player(label) if what == 'player' else self.fills(label, what)
                except Exception as e:
                    import traceback
                    traceback.print_exc()
                    self.note(step=step, error=repr(e)[:300])
        finally:
            self.keep_trace()
            stop.write_text('1')
            self.target.write_text('0')
            self.close_menu()
            param('N4N0/Screen/Replace', False)
            self.keeper.off()
            self.keeper.stop.set()
            try:
                load.wait(20)
            except subprocess.TimeoutExpired:
                load.kill()
            for label, exe in exes.items():
                d = self.out / f'logs-{label}'
                d.mkdir(exist_ok=True)
                for f in ('vr-test.log', 'n4n0-screen.log', 'n4n0-pointer.log', 'n4n0-pictures.log', 'n4n0-app/n4n0.log'):
                    s = Path(exe).parent / 'logs' / f
                    if s.exists():
                        (d / s.name).write_bytes(s.read_bytes())
        print('turn', 'MEASURED' if proven else "STOPPED: N4N0's menu did not open on the avatar's screen", flush=True)
        return 0 if proven else 3

    def dry(self):
        """SteamVR only: still but for a nudge every 5.6 s must stay worn; still alone goes off; the film; each app's port."""
        import activity as av
        ok = True
        p = av.Activity()
        self.keeper.sway()
        time.sleep(3)

        def watch(seconds, nudges):
            self.keeper.still([time.perf_counter() + n for n in nudges])
            seen, end = [], time.time() + seconds
            while time.time() < end:
                seen.append(p.level())
                time.sleep(0.25)
            return seen
        a = watch(22, [5.6, 11.2, 16.8])
        b = watch(16, [])
        self.keeper.sway()
        time.sleep(2)
        ok &= all(v in (1, 2) for v in a) and any(v not in (1, 2) for v in b) and p.level() in (1, 2)
        self.note(step='dry nudges', kept=sorted(set(a)), still=sorted(set(b)), after=p.level(), ok=ok)
        self.rate = Rate()
        m = self.film(self.out / 'dry-film', 8.0, 15, time.perf_counter, [5.6])
        rows = [json.loads(l) for l in (self.out / 'dry-film' / 'f-motion.jsonl').read_text().splitlines()]
        gaps = sorted(y['before_qpc'] - x['before_qpc'] for x, y in zip(rows, rows[1:]))
        fine = m['frames'] >= 130 and m['exit'] == [0, 0] and len(m['nudges']) == 1
        ok &= fine
        self.note(step='dry film', frames=m['frames'], exit=m['exit'], err=m['err'], nudges=len(m['nudges']), size=[rows[0]['width'], rows[0]['height']],
                  gap_ms=[round(1000 * gaps[len(gaps) // 2]), round(1000 * gaps[-1])], ok=fine)
        for exe in self.a.app:
            exe = Path(exe)
            (exe.parent / 'logs').mkdir(exist_ok=True)
            r = self.pf.call(self.owner, {'action': 'app', 'app_exe': str(exe), 'logs': str(exe.parent / 'logs')})
            # The same isolation check as preflight's step_app (2026-12-22: it cost a launch, no rehearsal had run it).
            account = r.get('account')
            problem = self.pf.sandbox.app_account_problem(r['app_pid'], account) if account else 'no stand-in account'
            port = self.find_port(exe, 30)
            self.note(step='dry app', exe=exe.parent.name, osc_port=port, isolation_problem=problem)
            ok &= bool(port) and not problem
            self.pf.call(self.owner, {'action': 'app_stop'}, timeout=95)
            time.sleep(1.5)
        self.keeper.stop.set()
        print('dry', 'PASSED' if ok else 'FAILED', flush=True)
        return 0 if ok else 1


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest='cmd', required=True)
    d = sub.add_parser('dry')
    t = sub.add_parser('turn')
    for p in (d, t):
        p.add_argument('--owner', required=True)
        p.add_argument('--out', required=True)
        p.add_argument('--budget-s', type=int, default=1200)
    d.add_argument('--app', action='append', default=[])
    t.add_argument('--main', required=True)
    t.add_argument('--branch', required=True)
    t.add_argument('--plan', default='main:full,main:20,branch:20,branch:full,branch:player,main:player')
    a = ap.parse_args()
    live = Live(a)
    return live.dry() if a.cmd == 'dry' else live.turn()


if __name__ == '__main__':
    code = main()
    sys.stdout.flush()
    import os
    os._exit(code or 0)     # the timing threads hold SteamVR's client: no hang at the end
