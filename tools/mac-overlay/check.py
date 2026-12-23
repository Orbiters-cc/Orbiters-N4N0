#!/usr/bin/env python3
"""The Mac's overlay (overlay/orbit/desktop_mac) over the engine's real window server, with no game, no Steam and no person.

    tools/mac-overlay/check.py [--render-percent N] [--force] [--pictures FOLDER] [--wsd PATH] [--no-channel] [--headers PATH] [--app PATH]

With a `wsd` that lets the pointer go where its game does (obelisk-cli 0.1.15), the parts are clicked with no key, as that engine's are, and the ring round the wheel is picked by
the mouse's movement; with one from before, or with --no-channel, by Left Option.

It opens a bundle of its own around the engine's `wsd`, has game.c show a full-screen window there as VRChat's is (holding the pointer, its cursor hidden, real frames of VRChat's
menus stretched by the render percent), and turns the app's own loop over it (`orbiters-desktop --orbit-lab desk`) with a keyboard made up here. It covers the screen for about a
minute: it starts only while nobody has used this Mac for two minutes (--force: anyway), and ends when somebody does. Screen Recording is needed of the program it is started from.
"""
import _thread, argparse, ctypes, glob, json, math, os, pathlib, plistlib, queue, re, shutil, signal, struct, subprocess, sys, tempfile, threading, time

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parent.parent
TESTDATA = REPO / "crates/orbiters-desktop/src/overlay/orbit/testdata"
# Every list of the Mac's overlay that a trackpad scrolls, as `--orbit-lab`'s `sheet` names them: `--only hands` runs its trackpad's hands over each.
SURFACES = ("Instances", "Worlds", "Pictures", "Results", "VideoHistory", "AvatarGun", "Social")

def idle():
    out = subprocess.run(["ioreg", "-c", "IOHIDSystem"], capture_output=True, text=True).stdout
    return int(re.search(r'"HIDIdleTime" = (\d+)', out).group(1)) / 1e9

def locked():
    """Whether the screen is locked: macOS then shows nothing of any window, and nothing here could be told."""
    out = subprocess.run(["ioreg", "-n", "Root", "-d1"], capture_output=True, text=True).stdout
    return re.search(r'"CGSSessionScreenIsLocked"=Yes', out) is not None

class Mouse:
    """Real clicks of the mouse, as the person's: macOS does more with one than with an event of our own (it raises the window clicked). Only where the pointer already is,
    which is over a window of ours."""
    class Point(ctypes.Structure):
        _fields_ = [("x", ctypes.c_double), ("y", ctypes.c_double)]
    def __init__(self):
        cg = self.cg = ctypes.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
        cg.CGEventCreate.restype, cg.CGEventCreate.argtypes = ctypes.c_void_p, [ctypes.c_void_p]
        cg.CGEventGetLocation.restype, cg.CGEventGetLocation.argtypes = self.Point, [ctypes.c_void_p]
        cg.CGEventCreateMouseEvent.restype = ctypes.c_void_p
        cg.CGEventCreateMouseEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint32, self.Point, ctypes.c_uint32]
        cg.CGEventPost.argtypes = [ctypes.c_uint32, ctypes.c_void_p]
        cg.CGPreflightPostEventAccess.restype = ctypes.c_bool
        cg.CGEventSetIntegerValueField.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_int64]
        cg.CGCursorIsVisible.restype = ctypes.c_bool
        self.allowed, self.at = cg.CGPreflightPostEventAccess(), 0.0
    def where(self):
        p = self.cg.CGEventGetLocation(self.cg.CGEventCreate(None))
        return p.x, p.y
    def move(self, x, y, dx=0, dy=0):
        """The mouse's own movement: to a place, or (where the game holds the pointer) by so much."""
        self.at = time.time()
        e = self.cg.CGEventCreateMouseEvent(None, 5, self.Point(x, y), 0)
        self.cg.CGEventSetIntegerValueField(e, 4, int(dx))
        self.cg.CGEventSetIntegerValueField(e, 5, int(dy))
        self.cg.CGEventPost(0, e)
    def push(self, dx, dy, seconds=0.12):
        """A stroke of the mouse while the game holds the pointer."""
        n = max(1, int(seconds / 0.008))
        x, y = self.where()
        done = [0, 0]
        for i in range(1, n + 1):
            step = [int(round(v * i / n)) - d for v, d in zip((dx, dy), done)]
            done = [d + s for d, s in zip(done, step)]
            self.move(x, y, *step)
            time.sleep(0.008)
    def scroll(self, dy, phase=0, momentum=0, dx=0):
        """A trackpad's scroll where the pointer is, as macOS makes it: in points (continuous), with its phase (1 began, 2 changed, 4 ended, 128 may begin) or its
        momentum's (1 begins, 2 goes on, 3 ends)."""
        self.at = time.time()
        cg = self.cg
        if not hasattr(self, "_scroll"):
            cg.CGEventCreateScrollWheelEvent2.restype = ctypes.c_void_p
            cg.CGEventCreateScrollWheelEvent2.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_int32, ctypes.c_int32, ctypes.c_int32]
            cg.CGEventSetDoubleValueField.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_double]
            cg.CFRelease.argtypes = [ctypes.c_void_p]
            self._scroll = True
        e = cg.CGEventCreateScrollWheelEvent2(None, 0, 2, int(round(dy)), int(round(dx)), 0)
        # (points to the hundredth, as a trackpad's are: kCGScrollWheelEventPointDeltaAxis1 and 2, FixedPtDelta likewise)
        for field, value in ((96, dy), (97, dx), (93, dy), (94, dx)):
            cg.CGEventSetDoubleValueField(e, field, float(value))
        cg.CGEventSetIntegerValueField(e, 88, 1)
        cg.CGEventSetIntegerValueField(e, 99, phase)
        cg.CGEventSetIntegerValueField(e, 123, momentum)
        cg.CGEventPost(0, e)
        cg.CFRelease(e)
    def post(self, kind):
        self.at = time.time()
        at = self.cg.CGEventGetLocation(self.cg.CGEventCreate(None))
        self.cg.CGEventPost(0, self.cg.CGEventCreateMouseEvent(None, kind, at, 0))
    def button_at(self, kind, x, y):
        """The left button at a place, as the hardware gives it: 1 pressed, 6 dragged there (held), 2 let go. A dragged event moves the pointer there."""
        self.at = time.time()
        self.cg.CGEventPost(0, self.cg.CGEventCreateMouseEvent(None, kind, self.Point(x, y), 0))

class Lines:
    """A program whose lines are kept as they come."""
    def __init__(self, args, **kw):
        self.p = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=kw.pop("stderr", subprocess.DEVNULL), text=True, bufsize=1, **kw)
        self.lines, self.new = [], queue.Queue()
        threading.Thread(target=self.read, daemon=True).start()
    def read(self):
        for line in self.p.stdout:
            line = line.rstrip("\n")
            self.lines.append((time.time(), line))
            self.new.put(line)
    def say(self, line):
        try:
            self.p.stdin.write(line + "\n"); self.p.stdin.flush()
        except (BrokenPipeError, ValueError):
            pass
    def wait(self, found, seconds, since=0):
        until = time.time() + seconds
        while True:
            for at, line in self.lines[since:]:
                got = found(line)
                if got:
                    return got
            if time.time() > until or self.p.poll() is not None and time.time() > until - seconds + 1:
                return None
            time.sleep(0.005)
    def end(self):
        if self.p.poll() is None:
            self.p.kill()
        self.p.wait()

class Check:
    def __init__(self, a):
        self.a, self.failed, self.notes = a, [], {}
        self.tmp = pathlib.Path(tempfile.mkdtemp(prefix="orbo."))
        self.wsd_pid, self.game, self.desk, self.camera_man = None, None, None, None
        self.app = None
        self.mouse = Mouse()

    def ok(self, name, good, why=""):
        print(("PASS  " if good else "FAIL  ") + name + (f"  ({why})" if why and not good else ""), flush=True)
        if not good:
            self.failed.append(name)
        return good

    def note(self, name, value):
        self.notes[name] = value
        print(f"      {name}: {value}", flush=True)

    # ---- the engine's window server and its one client
    def start_game(self):
        wsd = self.a.wsd or sorted(glob.glob(os.path.expanduser("~/Library/Application Support/cc.orbiters.obelisk-cli/Voile/*/linux/engine/wsd")))[-1]
        self.app = self.tmp / "OverlayCheck.app"
        (self.app / "Contents/MacOS").mkdir(parents=True)
        shutil.copy2(wsd, self.app / "Contents/MacOS/wsd")
        (self.app / "Contents/Info.plist").write_bytes(plistlib.dumps({"CFBundleName": "OverlayCheck", "CFBundleIdentifier": "cc.orbiters.overlay-check", "CFBundleExecutable": "wsd", "CFBundlePackageType": "APPL"}))
        self.dir = self.tmp / "wsd"
        self.dir.mkdir(mode=0o700)
        self.log = self.tmp / "wsd.log"
        # An engine that lets the pointer go, and says so: with the options the launcher gives it for VRChat.
        self.host = self.tmp / "h"
        self.host.mkdir(mode=0o700)
        frees = b"--free-unconfined-pointer" in pathlib.Path(wsd).read_bytes()
        self.free = frees and not self.a.no_channel
        self.lets_go, self.takes = ("pointer given back (focus lost)", "pointer held by the game (focus back") if frees else ("focus lost, relative mouse suspended", "relative mouse resumed")
        options = (["--free-unconfined-pointer"] if frees else []) + (["--pointer-socket", str(self.host / "pointer.sock")] if self.free else [])
        self.note("the engine", "lets the pointer go" + ("" if self.free else ", its word of it not given") if frees else "holds the pointer")
        subprocess.run(["open", "-n", "--stderr", str(self.log), "--stdout", str(self.log), str(self.app), "--args", "--dir", str(self.dir)] + options + (["--render-percent", str(self.a.render_percent)] if self.a.render_percent < 100 else []), check=True)
        sock = self.dir / "wsd.sock"
        for _ in range(100):
            if sock.exists():
                break
            time.sleep(0.05)
        if not self.wait_log("(pid ", 5):
            sys.exit("the window server did not start: " + self.tail())
        self.wsd_pid = int(re.search(r"\(pid (\d+)", self.log.read_text()).group(1))
        client = self.tmp / "game"
        subprocess.run(["cc", "-O2", "-I", self.a.headers, "-o", str(client), str(HERE / "game.c")], check=True)
        frames = self.tmp / "frames"
        self.game = Lines([str(client), str(sock), str(frames)])
        size = self.game.wait(lambda l: re.match(r"size (\d+) (\d+)", l), 5)
        self.size = (int(size.group(1)), int(size.group(2)))
        self.note("the game draws", f"{self.size[0]} x {self.size[1]}")
        subprocess.run([self.a.app, "--orbit-lab", "frames", str(TESTDATA), str(frames), str(self.size[0]), str(self.size[1])], check=True, stdout=subprocess.DEVNULL)
        if self.a.only in ("translate", "together"):
            subprocess.run([self.a.app, "--orbit-lab", "camera-signs", str(frames), str(self.size[0]), str(self.size[1])], check=True)
        self.game.say("ready")
        # If another window has focus, leave it alone. We cannot yet verify a click target.
        there = self.ok("the game's window has the keyboard, full screen", bool(self.game.wait(lambda l: l == "focus 1", 10)) and bool(self.wait_log("relative mouse on", 5)), self.tail())
        if frees:
            self.game.say("lock")
            there = there and self.ok("the engine holds the pointer, as while playing", self.wait_log("pointer held by the game", 3), self.tail())
        return there

    def tail(self):
        return self.log.read_text()[-400:] if hasattr(self, "log") and self.log.exists() else ""

    def wait_log(self, what, seconds, since=0):
        until = time.time() + seconds
        while time.time() < until:
            if what in self.log.read_text()[since:]:
                return True
            time.sleep(0.01)
        return False

    def start_desk(self):
        # (macOS's allocator as the service starts the overlay with it: what is let go is given back)
        # A home of its own, with VRChat's settings as the lab's room is seen (its view 60 degrees high): never the person's.
        account = self.tmp / "account"
        prefix = account / "Home/Library/Application Support/cc.orbiters.obelisk-cli/Prefixes/steam-438100-windows-linux/prefix"
        prefix.mkdir(parents=True, exist_ok=True)
        (prefix / "user.reg").write_text('WINE REGISTRY Version 2\n\n[Software\\\\VRChat\\\\VRChat] 1700000000\n"FIELD_OF_VIEW_h2031753091"=hex(4):' + ",".join(f"{b:02x}" for b in struct.pack("<d", 60.0)) + "\n")
        self.desk = Lines([self.a.app, "--orbit-lab", "desk", str(self.wsd_pid)] + ([str(self.host)] if self.free else []), stderr=open(self.tmp / "desk.err", "a"), env={**os.environ, "MallocLargeCache": "0", "ORBITERS_SETUP_SANDBOX": str(account)})

    # ---- what the overlay does
    def doing(self, good, seconds=3.0, since=None):
        """Waits until what it does is as `good` says; returns it and how long it took."""
        since = len(self.desk.lines) if since is None else since
        began, until = time.time(), time.time() + seconds
        self.desk.say("say")
        seen = None
        while time.time() < until:
            for at, line in self.desk.lines[since:]:
                try:
                    said = json.loads(line)
                except ValueError:
                    continue
                if "doing" in said:
                    seen = said["doing"]
                    if good(seen):
                        return seen, at - began
            time.sleep(0.004)
        return None, seen

    def tell(self, *lines):
        for line in lines:
            self.desk.say(line)

    def tap(self, key):
        self.tell(f"press {key}")
        time.sleep(0.08)
        self.tell(f"let go {key}")

    def answer(self, command, key, seconds=3):
        since = len(self.desk.lines)
        self.desk.say(command)
        def found(line):
            try:
                said = json.loads(line)
            except ValueError:
                return None
            return said if key in said else None
        got = self.desk.wait(found, seconds, since)
        return got[key] if got else None

    def cpu(self, seconds):
        self.answer("cpu", "cpu_percent")
        time.sleep(seconds)
        return self.answer("cpu", "cpu_percent")

    def shown_rate(self, seconds):
        def last():
            for _, line in reversed(self.game.lines):
                m = re.match(r"shown (\d+) zero (\d+)", line)
                if m:
                    return int(m.group(1)), int(m.group(2))
            return 0, 0
        time.sleep(0.6)
        a = last(); time.sleep(seconds); b = last()
        return (b[0] - a[0]) / seconds, b[1] - a[1]

    def save(self, name):
        if self.a.pictures:
            os.makedirs(self.a.pictures, exist_ok=True)
            self.answer(f"save {self.a.pictures}/{name}.png", "saved", 30)

    def ring_place(self, name):
        open_, _ = self.open_wheel(name)
        if open_ is None:
            return None
        time.sleep(0.7)
        return self.answer("spot WheelWorlds", "spot")

    def client_high(self):
        return self.answer("client", "client")[1]

    def close_menu(self):
        self.game.say("show none")
        self.game.say("lock")
        return self.doing(lambda d: d["open"] is None and not d["looking"] and not d["shown"], 5)

    def click(self):
        """A real click where the pointer is, when macOS allows it of the program this runs in, and only on a window of ours or of the game's: with a question of macOS's over
        them (it lies over every window, whatever its level, and waits for a person), an event of our own instead."""
        if not self.mouse.allowed or self.answer("top", "top") not in ("ours", "game"):
            if self.mouse.allowed and "another program's window" not in self.notes:
                self.note("another program's window", "lies over part of them: no real click there")
            self.tell("click")
            return
        self.tell("button down"); self.mouse.post(1); time.sleep(0.08)
        self.tell("button up"); self.mouse.post(2)

    def over(self, zone, action=None):
        """The pointer over a part, or the control of it that does `action`: by the mouse itself where it is the person's."""
        if not self.free:
            return self.answer(f"point {zone}" if action is None else f"control {zone} {action}", "pointed")
        # (the parts move a little as they come)
        place = None
        for _ in range(20):
            now = self.answer("place " + zone + (f" {action}" if action else ""), "place")
            if now and now == place:
                break
            place = now
            time.sleep(0.05)
        if not place:
            return False
        x, y = self.mouse.where()
        for i in range(1, 9):
            self.mouse.move(x + (place[0] - x) * i / 8, y + (place[1] - y) * i / 8, (place[0] - x) / 8, (place[1] - y) / 8)
            time.sleep(0.01)
        time.sleep(0.1)
        return True

    def page_shows(self, name):
        """A short time after a press, with no input since: the page's own panel has a picture on the screen (macOS's, not ours), and nothing of ours hides it."""
        time.sleep(0.5)
        # macOS can take several seconds to return the first capture. A late reply
        # must never count as a picture of the next page.
        request = time.monotonic_ns()
        seen = self.answer(f"panel Takeover {request}", f"panel-{request}", 30)
        self.ok(f"{name}: its page is on the screen, painted, with nothing of ours over it", bool(seen) and seen["opaque"] > 0.9 and seen["spread"] > 4 and not seen["over"], str(seen))

    def open_wheel(self, name="wheel"):
        self.game.say("lock")
        self.game.say(f"show {name}")
        time.sleep(0.15)
        since = len(self.desk.lines)
        self.tap("r")
        return self.doing(lambda d: d["open"] == "Wheel" and len(d["shown"]) >= 5, 4, since)

    def run(self):
        if self.a.only == "translate":
            # (before the game: over a full-screen window macOS takes long to begin a picture of the whole screen)
            wide = int(self.mouse.cg.CGDisplayPixelsWide(self.mouse.cg.CGMainDisplayID())) & ~1
            high = int(self.mouse.cg.CGDisplayPixelsHigh(self.mouse.cg.CGMainDisplayID())) & ~1
            self.camera_man = Lines([self.a.app, "--orbit-lab", "film", str(wide), str(high)], stderr=open(self.tmp / "film.err", "a"))
            if not self.ok("the screen can be filmed", bool(self.camera_man.wait(lambda l: l == "ready", 25)), (self.tmp / "film.err").read_text()[-300:]):
                return
        if not self.start_game():
            return
        self.start_desk()
        if self.a.only == "hands":
            self.doing(lambda d: not d["looking"] and not d["shown"], 6)
            time.sleep(1.8)
            self.hands()
            self.tell("quit")
            return
        if self.a.only == "translate":
            self.translate()
            self.tell("quit")
            return
        rests, _ = self.doing(lambda d: not d["looking"] and not d["shown"], 6)
        self.ok("it looks once as the game comes in front, finds no menu, and rests", rests is not None)
        time.sleep(1.8)
        rests, seen = self.doing(lambda d: not d["looking"] and not d["shown"] and not d["held"], 3)
        self.ok("at rest: no picture is taken, no window shows, no keyboard is held", rests is not None, str(seen))
        base, _ = self.shown_rate(2)
        self.note("frames shown a second with nothing over the game", round(base, 1))
        if self.a.only == "capture":
            self.capture(base)
            self.tell("quit")
            return
        if self.a.only == "quick":
            self.quick_menu()
            self.tell("quit")
            return
        if self.a.only == "together":
            self.together(base)
            self.tell("quit")
            return
        if self.a.only == "camera":
            self.camera(base)
            self.tell("quit")
            return
        self.note("processor at rest, the game in front, % of a core", round(self.cpu(10), 2))

        since = len(self.desk.lines)
        self.tap("esc")
        looked, _ = self.doing(lambda d: d["looking"], 2, since)
        self.ok("Esc starts a look", looked is not None)
        rests, _ = self.doing(lambda d: not d["looking"] and d["open"] is None, 4)
        self.ok("a key that opened no menu shows nothing, and the picture ends", rests is not None)

        open_, took = self.open_wheel()
        if not self.ok("R with VRChat's wheel up brings the ring", open_ is not None, f"{took} {self.tail()}"):
            return
        self.note("from R to the ring, seconds", round(took, 3))
        time.sleep(0.6)
        self.save("ring")
        self.ok("nothing takes the mouse", open_["catching"] == 0 and not open_["held"])
        self.ok("the 3D pictures cell is not there (six cells less one, the caption)", 5 <= len(open_["shown"]) <= 7, str(open_["shown"]))
        order = self.answer("order", "order")
        ours = [w for w in order if w[0] == "ours"]
        self.ok("the parts lie over the game's window, one level above it", bool(ours) and order[-1][0] == "game" and order[-1][1] == 25 and all(26 <= w[1] <= 31 for w in ours), str(order))
        rate, zero = self.shown_rate(3)
        self.note("frames shown a second under the ring", round(rate, 1))
        self.ok("macOS goes on showing the game's frames under the ring", rate > 0.9 * base and zero == 0, f"{rate} of {base}, {zero} not shown")
        self.ok("wsd never says its window is not shown", "not shown by macOS" not in self.log.read_text())
        self.note("processor with the ring up, % of a core", round(self.cpu(6), 2))

        if self.free:
            self.gesture(base)
        else:
            self.option_on_the_wheel(base)

        # A page, opened by its number: the keyboard with no key held.
        self.page_from_the_wheel(base)
        self.trackpad()
        rests, seen = self.close_menu()
        self.ok("VRChat's menu gone: the parts go, and no picture runs", rests is not None, str(seen))
        self.hands()
        self.quick_menu()
        self.camera(base)
        self.desk.end()
        self.start_desk()
        self.game.say("show none")
        time.sleep(2.5)
        self.game.say("quit")
        gone, seen = self.doing(lambda d: not d["shown"] and not d["looking"], 4)
        self.ok("the game ended: nothing shows, and the overlay is alive", gone is not None and self.desk.p.poll() is None, str(seen))
        self.note("processor with no game, % of a core", round(self.cpu(5), 2))
        self.tell("quit")

    # ---- translation over a room that turns
    def said_of_translation(self, since=0):
        return [(at, json.loads(line)["said"]) for at, line in self.desk.lines[since:] if '"said":"translate ' in line]

    def translate(self):
        """The room of lab_translate.rs with signs in several languages, its camera turning and walking at each of the game's paces, filmed as a person sees it, then measured."""
        out = pathlib.Path(self.a.films or sys.exit("--films FOLDER"))
        out.mkdir(parents=True, exist_ok=True)
        frames = self.tmp / "frames"
        subprocess.run([self.a.app, "--orbit-lab", "signs", str(frames)], check=True)
        (frames / "size.txt").write_text(f"{self.size[0]} {self.size[1]}\n")
        for name in ("wall.png", "signs.txt"):
            shutil.copy2(frames / name, out / name)
        films = []
        clock = lambda: time.clock_gettime(time.CLOCK_UPTIME_RAW)
        for fps in [int(v) for v in self.a.fps.split(",")]:
            self.tell("translate off")
            self.game.say("text off")
            self.game.say(f"scene {fps} still")
            time.sleep(1.5)
            here = out / f"{fps}fps"
            here.mkdir(exist_ok=True)
            film, marks = self.tmp / f"{fps}.film", []
            moves = self.a.moves.split(",")
            camera, heard = self.camera_man, len(self.camera_man.lines)
            camera.say(f"to {film}")
            if not self.ok(f"{fps} fps: the screen is filmed", bool(camera.wait(lambda l: l == "filming", 8, heard)), str(camera.lines)):
                return
            began = clock()
            self.answer("cpu", "cpu_percent")
            # The signs' own words, with translation off.
            self.game.say("text on"); time.sleep(1.0)
            marks.append(("own", clock(), clock() + 0.8)); time.sleep(1.0)
            self.note(f"{fps} fps, translation off: processor, % of a core", round(self.answer("cpu", "cpu_percent") or -1, 1))
            self.game.say("text off"); time.sleep(0.5)
            # On, with nothing to read yet; then the words come.
            since, turned = len(self.desk.lines), time.time()
            self.tell("translate on")
            time.sleep(4.0)
            words = time.time()
            at = clock()
            self.game.say("text on")
            # (the five signs a translator changes, the far one out of the view; a busy Mac takes its time to load the models)
            while clock() - at < 45 and not any(int(what.split(" shown ")[1].split()[0]) >= 6 for _, what in self.said_of_translation(since)):
                time.sleep(0.1)
            time.sleep(0.7)
            marks.append(("appear", at, clock()))
            self.answer("cpu", "cpu_percent")
            marks.append(("translated", clock(), clock() + 1.4)); time.sleep(1.5)
            time.sleep(1.5)
            self.note(f"{fps} fps, on, at rest: processor, % of a core", round(self.answer("cpu", "cpu_percent") or -1, 1))
            # The same with stars that twinkle and a picture that moves beside the signs: their own words have not changed, so that nothing of them is read again.
            self.game.say("sky on"); time.sleep(6.0)
            self.answer("cpu", "cpu_percent"); looks = self.looks(since)
            time.sleep(10.0)
            self.note(f"{fps} fps, on, at rest beside what moves: processor, % of a core", round(self.answer("cpu", "cpu_percent") or -1, 1))
            self.note(f"{fps} fps, on, at rest beside what moves: looks read in ten seconds", self.looks(since) - looks)
            marks.append(("beside", clock() - 1.0, clock()))
            self.game.say("sky off"); time.sleep(1.0)
            self.answer("translate record", "record")
            for move in moves:
                self.answer("cpu", "cpu_percent")
                self.game.say(f"scene {fps} {move}")
                # (whole rounds of game.c's movement, which goes on to the end of the one it is in)
                at = clock(); time.sleep({"slow": 5.0, "walk": 8.0}.get(move, 4.8) - 0.3)
                marks.append((move, at, clock()))
                self.note(f"{fps} fps, {move}: processor, % of a core", round(self.answer("cpu", "cpu_percent") or -1, 1))
                self.game.say(f"scene {fps} still"); time.sleep(3.3)
                if move == "walk":
                    marks.append(("stopped", marks[-1][2], clock()))
            marks.append(("after", clock(), clock() + 0.9)); time.sleep(1.0)
            self.note(f"{fps} fps: memory of the overlay's process, MB", self.memory())
            self.tell("translate off")
            at = clock(); time.sleep(1.5)
            marks.append(("off", at + 0.7, clock()))
            for at, what in self.said_of_translation(since):
                print(f"      {at - turned:7.2f}  {what}")
            camera.say("stop")
            camera.wait(lambda l: l.startswith("filmed"), 20, heard)
            print("     ", [l for _, l in camera.lines[heard:]])
            (here / "marks.txt").write_text("".join(f"{n} {a:.4f} {b:.4f}\n" for n, a, b in marks))
            films.append((film, here))
            shutil.copy2(frames / "poses.txt", here / "poses.txt")
        self.translations_hidden(out)
        self.camera_translated(out)
        logs = self.answer("logs", "logs")
        if logs and os.path.isdir(logs):
            shutil.copytree(logs, out / "logs", dirs_exist_ok=True)
        self.tell("quit"); self.game.say("quit"); self.camera_man.end()
        for film, here in films:
            print(here.name)
            got = subprocess.run([str(REPO / "target/debug/examples/translate_film"), str(film), str(frames), str(here)], capture_output=True, text=True)
            (here / "numbers.jsonl").write_text(got.stdout + got.stderr)
            print(got.stdout + got.stderr[-2000:], flush=True)
            if not self.a.keep:
                film.unlink()

    def looks(self, since):
        """How many looks the reader has read since translation was turned on, as it says itself (said a few times a second at most)."""
        return int(([what.rsplit(" looks ")[-1] for _, what in self.said_of_translation(since)] or ["0"])[-1].strip('"') or 0)

    def memory(self):
        out = subprocess.run(["footprint", "-p", str(self.desk.p.pid)], capture_output=True, text=True).stdout
        m = re.search(r"Footprint: ([\d.]+ \w+)", out)
        return m.group(1) if m else out[-200:]

    def translations_hidden(self, out):
        """Gone while a menu of VRChat's and ours is up, and while another app is in front; back at once after."""
        def shown(want, seconds, since):
            began = time.time()
            while time.time() - began < seconds:
                said = [int(what.split(" shown ")[1].split()[0]) for _, what in self.said_of_translation(since)]
                if said and want(said[-1]):
                    return round(time.time() - began, 2)
                time.sleep(0.05)
        since = len(self.desk.lines)
        self.game.say("scene 30 still")
        self.game.say("text on")
        self.tell("translate on")
        if not self.ok("translations show before the menu", shown(lambda n: n >= 4, 45, since) is not None, str(self.said_of_translation(since)[-3:])):
            return
        since = len(self.desk.lines)
        self.game.say("show qm"); time.sleep(0.15); self.tap("esc")
        self.ok("VRChat's menu and ours up: no translation shows", shown(lambda n: n == 0, 4, since) is not None, str(self.said_of_translation(since)[-3:]))
        self.seen_as(out / "menu-up.png")
        since = len(self.desk.lines)
        self.game.say("scene 30 still")
        self.doing(lambda d: d["open"] is None and not d["shown"], 5)
        took = shown(lambda n: n >= 4, 20, since)
        self.ok("the menu gone: the translations are back", took is not None, str(self.said_of_translation(since)[-3:]))
        self.note("from the menu's end to the translations back, seconds", took)
        since, heard = len(self.desk.lines), len(self.game.lines)
        subprocess.run(["open", "-a", "Finder"])
        self.game.wait(lambda l: l == "deactivated", 4, heard)
        self.ok("another app in front: no translation shows", shown(lambda n: n == 0, 4, since) is not None, str(self.said_of_translation(since)[-3:]))
        since = len(self.desk.lines)
        subprocess.run(["open", str(self.app)])
        self.ok("the game in front again: they are back", shown(lambda n: n >= 4, 20, since) is not None, str(self.said_of_translation(since)[-3:]))
        self.tell("translate off")
        time.sleep(1.0)

    def camera_translated(self, out):
        """VRChat's camera panel with its Translate tile on, Translation itself off: what its picture shows is translated on it, and nothing beside it."""
        since, at = len(self.desk.lines), time.time()
        self.game.say("show camera")
        self.tell("camera open")
        self.tell("translate camera on")
        shown = lambda: [int(what.split(" shown ")[1].split()[0]) for _, what in self.said_of_translation(since)]
        while time.time() - at < 45 and max(shown() or [0]) < 2:
            time.sleep(0.1)
        self.ok("the camera's picture is translated on it, and only there", 2 <= max(shown() or [0]) <= 4, str(self.said_of_translation(since)[-3:]))
        self.note("from the tile to the first translation on the camera's picture, seconds", round(time.time() - at, 1))
        time.sleep(1.5)
        self.seen_as(out / "camera-translated.png")
        since = len(self.desk.lines)
        self.game.say("show none")
        self.tell("camera closed")
        time.sleep(2.0)
        self.ok("the camera closed: its translations are gone", (shown() or [0])[-1] == 0, str(self.said_of_translation(since)[-3:]))
        self.tell("translate camera off")

    def together(self, base):
        """Translation on while the overlay's other parts are up: a 3D capture turning on its page (none over it, its memory given back), VRChat's camera with our tiles beside it
        (translations under them, never over), and a page opened there as "See in 3D" does (none again)."""
        frames, folder = self.tmp / "frames", self.tmp / "captures"
        subprocess.run([self.a.app, "--orbit-lab", "signs", str(frames)], check=True)
        (frames / "size.txt").write_text(f"{self.size[0]} {self.size[1]}\n")
        # (a copy: the original is never opened here)
        shutil.copytree(self.a.session, folder / "session-check")
        self.tell(f"captures {folder}")
        def shown(want, seconds, since):
            began = time.time()
            while time.time() - began < seconds:
                said = [int(what.split(" shown ")[1].split()[0]) for _, what in self.said_of_translation(since)]
                if said and want(said[-1]):
                    return round(time.time() - began, 2)
                time.sleep(0.05)
        memory = lambda: self.view()["footprint_mb"]
        self.note("the overlay's memory before, MB", memory())
        since = len(self.desk.lines)
        self.game.say("text on"); self.game.say("scene 60 still")
        self.tell("translate on")
        if not self.ok("translations show", shown(lambda n: n >= 4, 60, since) is not None, str(self.said_of_translation(since)[-3:])):
            return
        self.note("with translation on, MB", memory())
        # A capture in 3D on its page.
        since = len(self.desk.lines)
        opened, seen = self.open_wheel()
        self.ok("the wheel opens while translation is on", opened is not None, str(seen))
        self.answer("sheet Pictures", "sheet")
        began, capture = time.time(), None
        while time.time() - began < 15 and capture is None:
            capture = self.answer("capture any", "capture")
            time.sleep(0.25)
        while time.time() - began < 60 and not ((self.view()["view"] or {}).get("frames") or 0) > 0:
            time.sleep(0.05)
        self.ok("the 3D capture is drawn while translation is on", ((self.view()["view"] or {}).get("frames") or 0) > 0, str(self.view()))
        self.ok("no translation shows over its page", shown(lambda n: n == 0, 4, since) is not None, str(self.said_of_translation(since)[-3:]))
        time.sleep(1.0)
        rate, zero = self.shown_rate(2)
        self.note("frames of the game shown a second behind it", round(rate, 1))
        self.ok("the game's frames go on behind both", rate > 0.9 * base and zero == 0, f"{rate} of {base}, {zero}")
        self.note("translation on and the capture open, MB", memory())
        self.screen("together-capture")
        since = len(self.desk.lines)
        self.close_menu()
        self.game.say("scene 60 still")
        took = shown(lambda n: n >= 4, 20, since)
        self.ok("its page closed: the translations are back", took is not None and self.view()["view"] is None, str(self.said_of_translation(since)[-3:]))
        self.note("from the page's end to the translations back, seconds", took)
        time.sleep(3.0)
        self.note("3 s after, MB", memory())
        # VRChat's camera open, all of the view translated: the tiles beside it lie over the translations.
        since = len(self.desk.lines)
        self.game.say("show camera"); self.tell("camera open")
        column = self.doing(lambda d: d["open"] == "Camera" and len(d["shown"]) >= 4, 6)[0]
        self.ok("the camera's tiles are beside it while translation is on", column is not None)
        came = shown(lambda n: n >= 2, 20, since)
        self.ok("the view round the camera is translated", came is not None, str(self.said_of_translation(since)[-3:]))
        time.sleep(1.5)
        self.screen("together-camera")
        order = [who for who, *_ in self.answer("order", "order") or []]
        self.ok("no translation lies over a tile", "own" in order and "ours" in order and max(i for i, w in enumerate(order) if w == "ours") < min(i for i, w in enumerate(order) if w == "own"), str(order))
        since = len(self.desk.lines)
        self.answer("sheet Pictures", "sheet")
        self.ok("a page opened beside the camera: no translation shows", shown(lambda n: n == 0, 4, since) is not None, str(self.said_of_translation(since)[-3:]))
        time.sleep(0.8)
        self.screen("together-camera-page")
        self.tell("camera closed"); self.close_menu()
        self.tell("translate off")
        for after in (2, 8):
            time.sleep(after)
            self.note(f"translation off for {after if after == 2 else 10} s, MB", memory())

    def seen_as(self, picture):
        """The whole screen as a person sees it now, from a film of half a second."""
        camera, film = self.camera_man, self.tmp / "still.film"
        heard = len(camera.lines)
        camera.say(f"to {film}")
        camera.wait(lambda l: l == "filming", 8, heard)
        time.sleep(0.5)
        camera.say("stop")
        camera.wait(lambda l: l.startswith("filmed"), 20, heard)
        subprocess.run([str(REPO / "target/debug/examples/translate_film"), "still", str(film), str(picture)])
        film.unlink(missing_ok=True)

    def camera(self, base):
        """VRChat's camera, where the engine gives its stream: the column beside its panel, and the ring's sixth cell."""
        self.desk.end()
        self.start_desk()
        self.game.say("show none")
        self.game.say("lock")
        # (it was put away in the Dock a moment ago)
        subprocess.run(["open", str(self.app)])
        time.sleep(0.6)
        self.mouse.move(6, 700); time.sleep(0.2)
        if self.answer("top", "top") == "game":
            self.mouse.post(1); time.sleep(0.08); self.mouse.post(2)
        self.tell("camera nothing")
        time.sleep(2.5)
        rests, seen = self.doing(lambda d: not d["looking"] and not d["shown"], 4)
        self.ok("with its camera closed, no picture is taken for it", rests is not None, str(seen))
        since = len(self.desk.lines)
        self.game.say("show camera")
        self.game.say("free" if self.free else "lock")
        self.tell("camera open")
        column, took = self.doing(lambda d: d["open"] == "Camera" and len(d["shown"]) >= 4, 4, since)
        self.ok("VRChat says its camera is open: the column is beside its panel", column is not None, str(took))
        if column:
            self.note("from VRChat's word to the column, seconds", round(took, 3))
            time.sleep(0.8)
            self.save("camera")
            rate, zero = self.shown_rate(2)
            self.ok("the game's frames go on beside it", rate > 0.9 * base and zero == 0, f"{rate} of {base}, {zero}")
            self.note("processor with the camera's column up, % of a core", round(self.cpu(5), 2))
            if not self.free:
                self.tell("press option")
                self.doing(lambda d: d["pointing"] and d["keyboard"], 2)
            heard, since = len(self.game.lines), len(self.desk.lines)
            there = self.over("CameraPeople") is True
            caught, seen = self.doing(lambda d: d["catching"] == 1, 2)
            self.ok("its first tile is under the pointer", there and caught is not None, f"{there} {seen} {self.answer('place CameraPeople', 'place')} {self.mouse.where()}")
            self.click()
            took = self.desk.wait(lambda l: '"n4n0 ' in l and "Photo" in l, 3, since)
            self.ok("a click on it asks for a 3D picture of people", bool(took), str([l for _, l in self.desk.lines[since:] if "said" in l][:4]))
            self.ok("with no click of it in the game", not any(l.startswith("button") for _, l in self.game.lines[heard:]))
            there = self.over("CameraClose") is True
            if there:
                since = len(self.desk.lines)
                self.click()
                hidden, seen = self.doing(lambda d: d["open"] is None and not d["shown"], 2, since)
                self.ok("Close hides only the camera tools", hidden is not None, str(seen))
                time.sleep(0.5)
                self.tell("camera closed")
                time.sleep(0.3)
                since = len(self.desk.lines)
                self.tell("camera open")
                back, seen = self.doing(lambda d: d["open"] == "Camera" and len(d["shown"]) >= 4, 4, since)
                self.ok("reopening the camera brings back the tools", back is not None, str(seen))
            self.ok("the camera tools have a Close button", there)
            self.tell("let go option")
        since = len(self.desk.lines)
        self.game.say("show none")
        self.tell("camera closed")
        gone, seen = self.doing(lambda d: d["open"] is None and not d["shown"] and not d["looking"], 4, since)
        self.ok("closed: the column goes, and no picture runs", gone is not None, str(seen))
        open_, took = self.open_wheel()
        self.ok("round the wheel, the 3D pictures cell is there", open_ is not None and len(open_["shown"]) >= 7, str(open_ and open_["shown"]) + str(took))
        time.sleep(0.6)
        self.save("ring-with-pictures")
        self.close_menu()
        # VRChat's OSC off: its last word was "closed", and a camera opened from its menu since is found by its panel alone.
        self.tell("osc off")
        time.sleep(0.5)
        open_, took = self.open_wheel()
        self.ok("OSC off: the ring still comes round the wheel", open_ is not None, str(took))
        time.sleep(0.6)
        self.save("ring-osc-off")
        since = len(self.desk.lines)
        self.game.say("show camera")
        column, seen = self.doing(lambda d: d["open"] == "Camera" and len(d["shown"]) >= 4, 5, since)
        self.ok("OSC off: a camera opened from the wheel has its tools", column is not None, str(seen))
        time.sleep(1.0)
        self.save("camera-osc-off")
        since = len(self.desk.lines)
        self.game.say("show none")
        gone, seen = self.doing(lambda d: d["open"] is None and not d["shown"], 5, since)
        self.ok("OSC off: closed, its tools go", gone is not None, str(seen))
        self.tell("osc on")

    def gesture(self, base):
        """The ring picked by the mouse's movement alone, while the game holds the pointer."""
        radius = 0.139 * self.client_high() / self.scale()
        at, heard = len(self.log.read_text()), len(self.game.lines)
        self.mouse.push(1.5 * radius, 0)
        time.sleep(1.6)
        still, seen = self.doing(lambda d: d["lit"] is None and d["open"] == "Wheel" and not d["sheet"], 1)
        self.ok("a flick to VRChat's rim lights none of ours, however long one stays", still is not None and not still["held"], str(seen))
        for dx, dy in ((0, 2.0), (-2.6, 0.4), (0, -3.0), (2.2, 0)):
            self.mouse.push(dx * radius, dy * radius, 0.15)
            time.sleep(0.5)
        lit = [l for _, l in self.desk.lines if '"lit":"' in l]
        self.ok("nor does going from slice to slice, as fast as one likes", not lit, str(lit[:1]))
        # Straight out to the right, twice: YouTube's cell (30 to 90 degrees) is there, a little up.
        self.mouse.push(-1.0 * radius, 0)
        self.tell("pick scroll 600")
        time.sleep(0.4)
        self.mouse.push(1.5 * radius, -0.5 * radius)
        time.sleep(0.4)
        since = len(self.desk.lines)
        self.mouse.push(1.0 * radius, -0.35 * radius)
        lit, seen = self.doing(lambda d: d["lit"] == "WheelYouTube", 2, since)
        self.ok("a push past the rim lights the cell there", lit is not None and not lit["held"] and lit["catching"] == 0, str(seen))
        self.save("pushed")
        time.sleep(1.2)
        still, _ = self.doing(lambda d: d["lit"] == "WheelYouTube" and not d["sheet"], 1)
        self.ok("with the scroll wheel chosen, a rest opens nothing", still is not None, str(_))
        self.note("processor with a cell lit, % of a core", round(self.cpu(3), 2))
        since = len(self.desk.lines)
        self.mouse.push(-1.1 * radius, 0.3 * radius)
        out, seen = self.doing(lambda d: d["lit"] is None, 2, since)
        self.ok("back inside the rim, it is out", out is not None, str(seen))
        # A click is VRChat's: what is lit goes out, and opens nothing.
        self.tell("pick both 600")
        time.sleep(0.4)
        self.mouse.push(1.5 * radius, -0.5 * radius)
        time.sleep(0.4)
        self.mouse.push(1.0 * radius, -0.35 * radius)
        self.doing(lambda d: d["lit"] == "WheelYouTube", 2)
        self.tell("button down")
        time.sleep(0.1)
        self.tell("button up")
        time.sleep(1.2)
        still, seen = self.doing(lambda d: d["lit"] is None and not d["sheet"], 1)
        self.ok("a click opens none of ours", still is not None, str(seen))
        # A notch.
        self.mouse.push(1.0 * radius, -0.35 * radius)
        lit, seen = self.doing(lambda d: d["lit"] == "WheelYouTube", 2)
        time.sleep(0.15)
        self.tell("scroll")
        page, took = self.doing(lambda d: d["sheet"], 2)
        self.ok("one notch of the scroll wheel opens it", lit is not None and page is not None, f"{seen} {took}")
        self.ok("the game was sent every move, and no button, all along", not any(l.startswith("button") for _, l in self.game.lines[heard:]))
        self.close_menu()
        time.sleep(0.4)
        # And a rest.
        if self.ok("the wheel again, for a rest", self.open_wheel()[0] is not None):
            time.sleep(0.5)
            self.mouse.push(0, 1.5 * radius)
            time.sleep(0.4)
            self.mouse.push(0, 1.0 * radius)
            lit, _ = self.doing(lambda d: d["lit"] is not None, 2)
            began = time.time()
            page, seen = self.doing(lambda d: d["sheet"] and d["keyboard"], 3)
            self.ok("a rest on it opens it, and its page has the mouse", lit is not None and page is not None, str(seen))
            self.note("from lit to open by a rest of 0.6 s, seconds", round(time.time() - began, 2))
        self.close_menu()
        time.sleep(0.4)
        self.ok("the wheel again", self.open_wheel()[0] is not None)
        rate, zero = self.shown_rate(2)
        self.ok("the game's frames go on", rate > 0.9 * base and zero == 0, f"{rate} of {base}")

    def scale(self):
        return self.answer("scale", "scale") or 2.0

    def option_on_the_wheel(self, base):
        at, heard = len(self.log.read_text()), len(self.game.lines)
        self.tell("press option")
        points, took = self.doing(lambda d: d["held"] and d["keyboard"] and d["pointing"], 2)
        self.ok("Left Option takes the keyboard and points", points is not None, str(took))
        self.ok("the engine lets the pointer go", self.wait_log(self.lets_go, 2, at), self.tail())
        self.ok("the game hears its window lost the keyboard, and stays the app in front", bool(self.game.wait(lambda l: l == "focus 0", 2, heard)) and not any(l == "deactivated" for _, l in self.game.lines[heard:]))
        order = self.answer("order", "order")
        self.ok("the game's window stays at its full-screen level", order[-1][0] == "game" and order[-1][1] == 25, str(order))
        self.ok("the pointer goes over a cell, whose window alone takes the mouse", self.answer("point WheelWorlds", "pointed") is True and self.doing(lambda d: d["catching"] == 1, 2)[0] is not None)
        rate, zero = self.shown_rate(2)
        self.ok("the game's frames go on while pointing", rate > 0.9 * base and zero == 0, f"{rate} of {base}")
        self.note("processor while pointing, % of a core", round(self.cpu(5), 2))
        at, heard = len(self.log.read_text()), len(self.game.lines)
        self.tell("let go option")
        back, _ = self.doing(lambda d: not d["held"] and d["catching"] == 0, 2)
        self.ok("let go, the game has its mouse again at once", back is not None and self.wait_log(self.takes, 2, at) and bool(self.game.wait(lambda l: l == "focus 1", 2, heard)))

    def page_from_the_wheel(self, base):
        self.tap("2")
        page, _ = self.doing(lambda d: d["sheet"] and d["keyboard"] and d["pointing"], 4)
        self.ok("a number opens its page, which keeps the mouse with no key held", page is not None)
        rate, zero = self.shown_rate(3)
        self.ok("the game's frames go on under a page", rate > 0.9 * base and zero == 0, f"{rate} of {base}, {zero}")
        self.ok("no part was left out to keep the game in sight", page is not None and page["left_out"] is None)
        since = len(self.desk.lines)
        self.tell("type 0")
        self.ok("a key typed in YouTube's search goes to N4N0's menu", bool(self.desk.wait(lambda l: '"typed Text' in l, 2, since)), str(self.desk.lines[-3:]))
        since = len(self.desk.lines)
        self.tell("type 53")
        self.ok("Esc there is the page's own Back", bool(self.desk.wait(lambda l: "typed Escape" in l, 2, since)))
        self.tap("esc")
        still, _ = self.doing(lambda d: d["open"] == "Wheel", 1)
        self.ok("an Esc the game never heard is not taken for its menu closing", still is not None)
        self.close_menu()

        # Another page, with no keyboard in it: Esc closes it.
        if self.ok("the wheel again", self.open_wheel()[0] is not None):
            self.tap("4")
            page, _ = self.doing(lambda d: d["sheet"] and d["pointing"], 4)
            self.ok("All tools opens", page is not None)
            time.sleep(1)
            self.note("processor with a page up, % of a core", round(self.cpu(5), 2))
            at = len(self.log.read_text())
            self.tell("type 53")
            gone, _ = self.doing(lambda d: not d["sheet"] and not d["held"], 3)
            self.ok("Esc closes the page, and the game has its keyboard again", gone is not None and self.wait_log(self.takes, 2, at))
        self.close_menu()
        # VRChat's wheel a little off its place, and smaller: found where it is, with the ring round it there.
        time.sleep(0.5)
        place = self.ring_place("wheel")
        self.close_menu()
        time.sleep(0.5)
        beside = self.ring_place("beside")
        self.ok("a wheel beside its place is found", beside is not None, str(beside))
        if place and beside:
            w, high = self.answer("client", "client")
            radius = 0.139 * high
            # It lies -0.06, +0.04 radii off, 0.93 times as large: its first cell's corner as far from its centre as in place, 0.93 times.
            centre = (w / 2 + 0.1556 * high, high / 2 + 0.1583 * high)
            want = tuple(centre[i] + (-0.06, 0.04)[i] * radius + 0.93 * (place[i] - centre[i]) for i in range(2))
            off = ((beside[0] - want[0]) / radius, (beside[1] - want[1]) / radius)
            self.note("that wheel's first cell from where it should be, in radii", (round(off[0], 3), round(off[1], 3)))
            self.ok("and the ring lies round it, as large", abs(off[0]) < 0.035 and abs(off[1]) < 0.035, f"{beside} against {want}")
        # VRChat's wheel as large and where it was in the owner's session on a Mac (1.25 times, 0.030 of the height right and down): the ring round it, as large.
        self.close_menu()
        time.sleep(0.5)
        larger = self.ring_place("larger")
        self.ok("a wheel 1.25 times as large is found", larger is not None, str(larger))
        if place and larger:
            w, high = self.answer("client", "client")
            radius = 0.139 * high
            # Its first cell's corner lies as far from the wheel's centre as in place, 1.25 times, round a centre 0.030 of the height right and down.
            centre = (w / 2 + 0.1556 * high, high / 2 + 0.1583 * high)
            want = tuple(centre[i] + (0.0299, 0.0303)[i] * high + 1.25 * (place[i] - centre[i]) for i in range(2))
            off = ((larger[0] - want[0]) / radius, (larger[1] - want[1]) / radius)
            self.note("that wheel's first cell from where it should be, in radii", (round(off[0], 3), round(off[1], 3)))
            self.ok("and the ring lies round it, as large", abs(off[0]) < 0.035 and abs(off[1]) < 0.035, f"{larger} against {want}")

    def trackpad(self):
        """Two fingers on a trackpad over a page's list, then macOS's momentum: real events of macOS's, posted where the pointer is (over the page, ours). The list must be
        where the sum of what was posted puts it, at every turn, with nothing of ours added, drawn at the display's pace while it moves, and at rest after."""
        if not self.ok("the wheel, for the Instances page", self.open_wheel()[0] is not None):
            return
        self.tap("5")
        page, _ = self.doing(lambda d: d["sheet"] and d["pointing"], 4)
        if not self.ok("its number opens the Instances page", page is not None):
            self.close_menu()
            return
        # (the page reads its rows as it opens: eighty visits after that)
        self.tell("fill instances 80")
        time.sleep(0.8)
        self.over("Takeover")
        if not self.mouse.allowed or self.answer("top", "top") != "ours":
            self.note("trackpad", "not measured: the pointer is not over a window of ours, or this shell may not post events")
            self.close_menu()
            return
        self.answer("trace", "trace")
        time.sleep(0.3)
        # 25 frames of fingers at 120 a second, uneven, then lifted, then 60 of momentum slowing, then its end.
        posted, t = [], 1 / 120
        self.mouse.scroll(0, phase=128); time.sleep(t)
        for i in range(25):
            # (whole points: a posted event's point delta is a whole number, where a trackpad's own has fractions)
            dy = -float(round(3.0 + (i % 5) * 1.7))
            self.mouse.scroll(dy, phase=1 if i == 0 else 2); posted.append(dy); time.sleep(t)
        self.mouse.scroll(0, phase=4); time.sleep(t)
        for i in range(60):
            dy = -float(max(1, round(14.0 * 0.94 ** i)))
            self.mouse.scroll(dy, momentum=1 if i == 0 else 2); posted.append(dy); time.sleep(t)
        self.mouse.scroll(0, momentum=3)
        time.sleep(0.6)
        got = self.answer("trace", "trace") or {}
        trace, unit, scale = got.get("rows") or [], got.get("unit"), got.get("scale")
        if not self.ok("its turns were traced", bool(trace) and unit and scale, str(got)[:300]):
            self.close_menu()
            return
        k = scale / unit
        sums = [0.0]
        for dy in posted:
            sums.append(sums[-1] - dy * k)
        start = trace[0][1]
        offsets = [row[1] - start for row in trace]
        # Every turn's place is a sum of the first so many events posted (to a hundredth of a unit), in order; and the last is the sum of them all.
        at, off_by = 0, 0.0
        for o in offsets:
            while at < len(sums) - 1 and abs(sums[at] - o) > 0.01 and sums[at] < o:
                at += 1
            off_by = max(off_by, abs(sums[at] - o))
        heard = trace[-1][4] - trace[0][4]
        self.note("trackpad: points posted, and heard by the page", (round(-sum(posted), 2), round(-heard, 2)))
        self.note("trackpad: posted, in the page's units", round(sums[-1], 2))
        self.note("trackpad: where the list ended, in the page's units", round(offsets[-1], 2))
        self.ok("the list went with each event, one to one, momentum included, and stopped where they put it", off_by < 0.02 and abs(offsets[-1] - sums[-1]) < 0.02, f"off by {off_by}")
        gliding = [row for row in trace if row[3]]
        if gliding:
            span = gliding[-1][0] - gliding[0][0]
            gaps = sorted(b[0] - a[0] for a, b in zip(gliding, gliding[1:]))
            pictures = gliding[-1][2] - gliding[0][2]
            self.note("trackpad: turns a second while it moved, and the median gap, ms", (round(len(gliding) / max(span, 1e-6), 1), round(1000 * gaps[len(gaps) // 2], 2) if gaps else None))
            self.note("trackpad: pictures of the page given to macOS a second while it moved", round(pictures / max(span, 1e-6), 1))
        # Before it and after it, the loop turns as it did (a page from the wheel holds the keyboard: a turn each 8 ms either way).
        first = next((i for i, row in enumerate(trace) if row[3]), len(trace))
        last = max((i for i, row in enumerate(trace) if row[3]), default=0)
        gap = lambda rows: sorted(b[0] - a[0] for a, b in zip(rows, rows[1:]))
        before, after = gap(trace[:first]), gap(trace[last + 1:])
        median = lambda g: round(1000 * g[len(g) // 2], 2) if g else None
        self.note("trackpad: the median gap between turns before it and after it, ms", (median(before), median(after)))
        self.ok("after it, the loop turns as before it", bool(after) and bool(before) and median(after) >= 0.8 * median(before), f"{median(before)} {median(after)}")
        self.bounce()
        self.close_menu()

    def stroke(self, fingers, lift=True, momentum=0.0, fades=0.94, frames=60):
        """Real trackpad events: the fingers' frames (points each, up positive: what is above shows), lifted, then macOS's momentum from `momentum` points a frame,
        slowing by `fades` each, and its end; 120 a second."""
        t = 1 / 120
        self.mouse.scroll(0, phase=128); time.sleep(t)
        for i, dy in enumerate(fingers):
            self.mouse.scroll(dy, phase=1 if i == 0 else 2); time.sleep(t)
        if lift:
            self.mouse.scroll(0, phase=4); time.sleep(t)
        if momentum:
            for i in range(frames):
                self.mouse.scroll(float(max(1, round(momentum * fades ** i))), momentum=1 if i == 0 else 2); time.sleep(t)
            self.mouse.scroll(0, momentum=3)

    def bounce_of(self, rows, began):
        """Of a list's trace after `began`: how far past its start it went (units), how long after its furthest it was home (s), and whether it swung (went back
        into the list past its start after it had come out, or out again on its way home)."""
        rows = [r for r in rows if r[0] >= began]
        if not rows:
            return None, None, None
        out = [i for i, r in enumerate(rows) if r[1] < 0]
        if not out:
            return 0.0, None, False
        furthest = min(out, key=lambda i: rows[i][1])
        home = next((i for i in range(furthest, len(rows)) if rows[i][1] == 0.0), None)
        back = rows[furthest:home + 1 if home is not None else len(rows)]
        swung = any(b[1] < a[1] - 1e-4 for a, b in zip(back, back[1:])) or any(r[1] > 1e-4 for r in rows[out[0]:])
        return -rows[furthest][1], (rows[home][0] - rows[furthest][0]) if home is not None else None, swung

    def bounce(self):
        """Apple's stretch and bounce, with real trackpad events: thrown into its start by macOS's momentum, the list goes past it in proportion to its speed and comes
        back with no swing, the rest of the momentum ignored; pulled past its start and let go, it comes back in about half a second; every page of ours that scrolls does it."""
        self.answer("trace", "trace")
        time.sleep(0.2)
        began = time.time()
        # From a few hundred units down, flung up: more momentum than there is list above.
        self.stroke([8.0] * 6, momentum=30.0)
        time.sleep(1.2)
        got = self.answer("trace", "trace") or {}
        rows = got.get("rows") or []
        k = (got.get("scale") or 1) / (got.get("unit") or 1)
        if not self.ok("the fling was traced", bool(rows)):
            return
        start = rows[0][0]
        past, back, swung = self.bounce_of(rows, start)
        self.note("bounce: the momentum into its start: past it by, units; home after its furthest, s", (round(past or 0, 2), round(back, 3) if back else None))
        self.ok("carried into its start by the momentum it goes past it, and comes home with no swing in about half a second", past and past > 3 and back and 0.2 < back < 0.75 and not swung, f"{past} {back} {swung}")
        moving = [r for r in rows if r[3]]
        if len(moving) > 1:
            span = moving[-1][0] - moving[0][0]
            self.note("bounce: turns and pictures of the page a second while it moved", (round(len(moving) / max(span, 1e-6), 1), round((moving[-1][2] - moving[0][2]) / max(span, 1e-6), 1)))
        self.ok("and at rest after", not rows[-1][3] and rows[-1][1] == 0.0, str(rows[-1]))
        # Pulled past its start, 300 points, and let go.
        time.sleep(0.3)
        self.answer("trace", "trace")
        self.stroke([10.0] * 30)
        time.sleep(1.2)
        got = self.answer("trace", "trace") or {}
        rows = got.get("rows") or []
        past, back, swung = self.bounce_of(rows, rows[0][0] if rows else 0)
        self.note("bounce: pulled 300 points past its start: shown past it by, units, of a pull of; home after its furthest, s", (round(past or 0, 2), round(300 * k, 1), round(back, 3) if back else None))
        self.ok("pulled past its start it gives as Apple's band does, and let go comes home with no swing in about half a second", past and 0.15 * 300 * k < past < 300 * k and back and 0.25 < back < 0.75 and not swung, f"{past} {back} {swung}")
        # Every page of ours that scrolls, its list short or long.
        for sheet in ("Pictures", "Results", "VideoHistory", "AvatarGun", "Social", "Worlds"):
            if self.answer(f"sheet {sheet}", "sheet") != sheet:
                self.ok(f"{sheet}: opened", False)
                continue
            time.sleep(0.8)
            # (the worlds' list, under the 3D view's place)
            self.over("Takeover", "0.25 0.85" if sheet == "Worlds" else None)
            top = self.answer("top", "top")
            if top != "ours":
                self.ok(f"{sheet}: the pointer is over it", False, f"{top} {self.answer('place Takeover', 'place')}")
                continue
            self.answer("trace", "trace")
            self.stroke([10.0] * 15)
            time.sleep(1.2)
            got = self.answer("trace", "trace") or {}
            rows = got.get("rows") or []
            past, back, swung = self.bounce_of(rows, rows[0][0] if rows else 0)
            self.note(f"bounce, {sheet}: past its start by, units; home after its furthest, s", (round(past or 0, 2), round(back, 3) if back else None))
            self.ok(f"{sheet}: the list gives past its start and comes home with no swing", past and past > 3 and back and back < 0.75 and not swung, f"{past} {back} {swung}")

    def hands(self):
        """What a person's hands give, in the order and with the silences a MacBook's trackpad and button give them, over the Instances page opened from VRChat's Quick
        Menu (with the engine that lets the pointer go, the mouse the person's, as Enzo has it), then the trackpad's over every other list a trackpad scrolls
        ([`trackpad_hands`], `SURFACES`). Enzo, on 0.3.13-dev.10: "if I drag it by keeping the mouse pressed, it
        abruptly stops and when I scroll with the trackpad, it stays stuck at the top of the stretch". A trackpad lifted held still says Ended (nothing in it) and then
        nothing at all; Cancelled for fingers that rested and lifted without moving; macOS's momentum only after fingers that left with speed, cut short with no end of it
        said when fingers are laid again; its events go to whatever window is under the pointer. A list must never rest stretched once nothing moves it."""
        t = 1 / 120
        if self.free:
            self.game.say("show qm")
            self.game.say("free")
            time.sleep(0.15)
            since = len(self.desk.lines)
            self.tap("esc")
            if not self.ok("hands: VRChat's Quick Menu brings the wing", self.doing(lambda d: d["open"] == "QuickMenu" and len(d["shown"]) >= 6, 4, since)[0] is not None):
                return
            time.sleep(0.6)
            self.over("WingInstances"); time.sleep(0.15); self.click()
        else:
            if not self.ok("hands: the wheel, for the Instances page", self.open_wheel()[0] is not None):
                return
            self.tap("5")
        if not self.ok("hands: the Instances page opens", self.doing(lambda d: d["sheet"], 4)[0] is not None):
            self.close_menu()
            return
        self.tell("fill instances 80")
        time.sleep(0.8)
        before = time.time(); clock = self.answer("clock", "clock"); after = time.time()
        offset = clock - (before + after) / 2
        now = lambda: time.time() + offset
        page_at = lambda fx, fy: self.answer(f"place Takeover {fx} {fy}", "place")
        def to(p):
            x, y = self.mouse.where()
            for i in range(1, 9):
                self.mouse.move(x + (p[0] - x) * i / 8, y + (p[1] - y) * i / 8, (p[0] - x) / 8, (p[1] - y) / 8)
                time.sleep(0.01)
            time.sleep(0.15)
        def begin(units, where=(0.5, 0.6)):
            self.tell(f"list at {units}")
            to(page_at(*where))
            time.sleep(0.5)
            self.answer("trace", "trace")
            return now()
        def rows_since(t0):
            got = self.answer("trace", "trace") or {}
            return [r for r in (got.get("rows") or []) if r[0] >= t0], (got.get("scale") or 1) / (got.get("unit") or 1)
        def value_at(rows, at):
            seen = [r[1] for r in rows if r[0] <= at]
            return seen[-1] if seen else (rows[0][1] if rows else None)
        def home_after(rows, at):
            """How long after `at` the list was at its start for good, at rest; None if it never was."""
            last_off = max((i for i, r in enumerate(rows) if r[1] != 0.0 or r[3]), default=-1)
            if last_off + 1 >= len(rows):
                return None
            return max(0.0, rows[last_off + 1][0] - at)
        swings = lambda rows: any(b[1] < a[1] - 1e-3 for a, b in zip(rows, rows[1:]))
        def tp(dy, phase=0, momentum=0):
            self.mouse.scroll(dy, phase=phase, momentum=momentum); time.sleep(t)
        if not self.mouse.allowed or (to(page_at(0.5, 0.6)) or self.answer("top", "top")) != "ours":
            self.note("hands", "not measured: the pointer is not over a window of ours, or this shell may not post events")
            self.close_menu()
            return
        # The page's own units in a point of the screen, by where its corners lie (1024 across it): what one to one is, whatever the lab says of itself.
        left, right = page_at(0.0, 0.5), page_at(1.0, 0.5)
        k_page = 1024.0 / (right[0] - left[0])
        # 0. Two fingers, 100 points up the trackpad, lifted held still inside the list: it went one to one, and stays.
        t0 = begin(300)
        tp(0, phase=128)
        for i in range(10):
            tp(-10.0, phase=1 if i == 0 else 2)
        tp(0, phase=4)
        time.sleep(0.4)
        rows, _ = rows_since(t0)
        went = rows[-1][1] - 300 if rows else None
        self.note("hands 0: 100 points of two fingers: the list went, units, for", (went is not None and round(went, 1), round(100 * k_page, 1)))
        self.ok("hands 0: two fingers move the list one to one", went is not None and abs(went - 100 * k_page) < 1.0, f"{went} {100 * k_page}")
        # 6. The button held on the list and dragged up the page, one to one; let go moving: thrown on.
        t0 = begin(300, (0.5, 0.8))
        x, y = self.mouse.where()
        self.tell("button down"); self.mouse.button_at(1, x, y); time.sleep(0.05)
        for i in range(1, 15):
            self.mouse.button_at(6, x, y - 14 * i); time.sleep(t)
        # (held still a moment, where the list is measured: the turn that reads the pointer comes up to 8 ms after its last move)
        time.sleep(0.1)
        still = now()
        for i in range(15, 19):
            self.mouse.button_at(6, x, y - 14 * i); time.sleep(t)
        let_go = now(); self.tell("button up"); self.mouse.button_at(2, x, y - 14 * 18)
        time.sleep(0.7)
        rows, k = rows_since(t0)
        held = value_at(rows, still)
        thrown = value_at(rows, let_go + 0.15)
        self.note("hands 6: a held drag of 196 points up the page: the list went, units, for; 0.15 s after let go it was on by", (held is not None and round(held - 300, 1), round(196 * k_page, 1), thrown is not None and value_at(rows, let_go) is not None and round(thrown - value_at(rows, let_go), 1)))
        self.ok("hands 6: a held drag follows the pointer one to one", held is not None and abs(held - 300 - 196 * k_page) < 1.5, f"{held} {196 * k_page}")
        went = value_at(rows, let_go)
        self.ok("hands 6: let go moving, the list is thrown on", went is not None and thrown is not None and thrown - went > 20, f"{went} {thrown}")
        # 7. The button held past the list's start, down off the page's foot, let go out there: the list goes on with the pointer on the band, and springs home.
        t0 = begin(0, (0.5, 0.8))
        foot = page_at(0.5, 1.0)[1]
        x, y = self.mouse.where()
        self.tell("button down"); self.mouse.button_at(1, x, y); time.sleep(0.05)
        crossed = None
        for i in range(1, 31):
            yi = y + 12 * i
            self.mouse.button_at(6, x, yi); time.sleep(t)
            if crossed is None and yi > foot + 24:
                crossed = now()
        time.sleep(0.05)
        let_go = now(); self.tell("button up"); self.mouse.button_at(2, x, y + 12 * 30)
        time.sleep(1.2)
        rows, k = rows_since(t0)
        at_foot, at_end = value_at(rows, crossed or let_go), value_at(rows, let_go)
        back = home_after(rows, let_go)
        self.note("hands 7: dragged 360 points down past its start: past it by, units, as the pointer left the page and at the end; home after let go, s", (at_foot is not None and round(-at_foot, 1), at_end is not None and round(-at_end, 1), back and round(back, 3)))
        self.ok("hands 7: held past the page's foot, the list goes on stretching with the pointer", at_foot is not None and at_end is not None and at_end < at_foot - 10, f"{at_foot} {at_end}")
        self.ok("hands 7: let go off the page, it springs home", back is not None and back < 0.8 and not rows[-1][3], f"{back}")
        # 8. A thumb resting on the trackpad through a held drag (macOS says MayBegin as it is laid, Cancelled as it lifts, after the button): thrown all the same, and
        # the thumb lifting takes nothing back.
        t0 = begin(300, (0.5, 0.8))
        tp(0, phase=128)
        x, y = self.mouse.where()
        self.tell("button down"); self.mouse.button_at(1, x, y); time.sleep(0.05)
        for i in range(1, 15):
            self.mouse.button_at(6, x, y - 14 * i); time.sleep(t)
        time.sleep(t)
        let_go = now(); self.tell("button up"); self.mouse.button_at(2, x, y - 14 * 14)
        time.sleep(0.3)
        lifts = now(); tp(0, phase=8)
        time.sleep(0.6)
        rows, k = rows_since(t0)
        held, thrown, before_lift = value_at(rows, let_go), value_at(rows, let_go + 0.15), value_at(rows, lifts)
        after_lift = [r[1] for r in rows if r[0] > lifts]
        self.note("hands 8: a thumb resting through the drag: on by 0.15 s after let go, units; least after the thumb lifted, of", (held is not None and thrown is not None and round(thrown - held, 1), after_lift and round(min(after_lift), 1), before_lift))
        self.ok("hands 8: a thumb resting on the trackpad through a held drag: thrown on let go all the same", held is not None and thrown is not None and thrown - held > 20, f"{held} {thrown}")
        self.ok("hands 8: and the thumb lifting takes nothing back", bool(after_lift) and before_lift is not None and min(after_lift) >= before_lift - 1, f"{before_lift} {min(after_lift) if after_lift else None}")
        # 9. The same thumb resting, the list held past its start and let go there: it springs home at once, not when the thumb lifts.
        t0 = begin(0, (0.5, 0.6))
        tp(0, phase=128)
        x, y = self.mouse.where()
        self.tell("button down"); self.mouse.button_at(1, x, y); time.sleep(0.05)
        for i in range(1, 13):
            self.mouse.button_at(6, x, y + 12 * i); time.sleep(t)
        time.sleep(0.1)
        let_go = now(); self.tell("button up"); self.mouse.button_at(2, x, y + 12 * 12)
        time.sleep(1.0)
        tp(0, phase=8)
        time.sleep(0.4)
        rows, _ = rows_since(t0)
        out, back = value_at(rows, let_go), home_after(rows, let_go)
        self.note("hands 9: a thumb resting, the list let go past its start: past it by, units; home after let go, s", (out is not None and round(-out, 1), back and round(back, 3)))
        self.ok("hands 9: a thumb resting on the trackpad, the list let go past its start springs home at once", out is not None and out < -10 and back is not None and back < 0.8, f"{out} {back}")
        # The trackpad's hands over every list a trackpad scrolls, Instances first (Enzo, on 0.3.13-dev.13: "still the same issue of the scroll getting stuck at the
        # stretch position", and no line of any scroll in his session's log: what he scrolled was not Instances, which alone these ran over).
        lines_from = 0
        logs = self.answer("logs", "logs")
        log = pathlib.Path(logs) / "vr-test.log" if logs else None
        lines_from = len(log.read_text().splitlines()) if log and log.exists() else 0
        tried = []
        for sheet in SURFACES:
            if sheet != "Instances":
                if self.answer(f"sheet {sheet}", "sheet") != sheet:
                    self.ok(f"hands, {sheet}: opened", False)
                    continue
                time.sleep(0.9)
            where = (0.25, 0.85) if sheet == "Worlds" else (0.5, 0.6)
            to(page_at(*where))
            if self.answer("top", "top") != "ours":
                self.ok(f"hands, {sheet}: the pointer is over it", False, f"{self.answer('place Takeover', 'place')}")
                continue
            tried.append(sheet)
            self.trackpad_hands(sheet, where, begin, rows_since, value_at, home_after, swings, tp, now)
        # What the lab's own vr-test.log said of it all: every gesture's events accounted for, each list by its name, and none left away from its rest.
        said = log.read_text().splitlines()[lines_from:] if log and log.exists() else []
        intake = [l for l in said if " scroll in: " in l]
        self.note("hands: lines of scroll events in vr-test.log, and of lists", (len(intake), len([l for l in said if " scroll: " in l])))
        if intake:
            self.note("hands: the account of the last gesture", intake[-1].split(" ", 1)[-1])
        for sheet in tried:
            # list_surface(Sheet::Social) logs the conversation as Surface::Talk.
            surface = "Talk" if sheet == "Social" else sheet
            self.ok(f"hands, {sheet}: vr-test.log says the list took its gestures, by name", any(f"went to: {surface} " in l or f", {surface} " in l.split("went to: ")[-1] for l in intake) and any(f"scroll: trackpad on {surface}," in l for l in said), f"{len(intake)} lines")
        self.ok("hands: every scroll event that reached the overlay is in an account of its gesture", bool(intake) and all("went to: -" not in l for l in intake), str(intake[-1:] if intake else said[-3:]))
        self.ok("hands: no list was left away from its rest", not any("NOT home" in l for l in said), str([l for l in said if "NOT home" in l][:2]))
        self.close_menu()
        time.sleep(0.5)

    def trackpad_hands(self, sheet, where, begin, rows_since, value_at, home_after, swings, tp, now):
        """The trackpad's hands over one list (Instances' own names as before; another's with its name): in the order and with the silences a MacBook's trackpad gives
        them. A list must never rest stretched once nothing moves it, and its way home must go on at the display's frames (Worlds' list stood stretched until something
        else of its page was painted, then jumped home)."""
        t = 1 / 120
        named = lambda n, what: f"hands {n}: {what}" if sheet == "Instances" else f"hands {n}, {sheet}: {what}"
        # (a list from its start: its own length matters not)
        mid = 150 if sheet == "Instances" else 0
        rest = 300 if sheet == "Instances" else 0
        def jumped(rows, at):
            """Its way home after `at`: whether it ever stood three frames at once away from its start, or came home from far in fewer than eight steps."""
            way = [r[1] for r in rows if r[0] >= at]
            far = min(way or [0])
            first = way.index(far) if way else 0
            way = way[first:]
            while len(way) > 1 and way[1] == way[0]:
                way = way[1:]
            steps = sum(1 for a, b in zip(way, way[1:]) if a != b)
            stood = any(a == b == c != 0.0 for a, b, c in zip(way, way[1:], way[2:]))
            return stood or (far < -20 and steps < 8)
        # 1. Pulled past its start, held still a moment, lifted (Ended, nothing in it), and then nothing at all.
        t0 = begin(0, where)
        tp(0, phase=128)
        for i in range(30):
            tp(10.0, phase=1 if i == 0 else 2)
        time.sleep(0.25)
        lifted = now(); tp(0, phase=4)
        time.sleep(1.3)
        rows, k = rows_since(t0)
        out, back = value_at(rows, lifted), home_after(rows, lifted)
        self.note(named(1, "lifted held still past its start: past it by, units; home after the lift, s"), (round(-(out or 0), 1), back and round(back, 3)))
        self.ok(named(1, "lifted held still past its start, with nothing after, it springs home at once"), out is not None and out < -10 and back is not None and back < 0.75 and not jumped(rows, lifted), f"{out} {back}")
        # 2. Pulled fast past its start and lifted moving: Ended with nothing in it, macOS's momentum 4 ms later, its end. One return home, no fight.
        t0 = begin(0, where)
        tp(0, phase=128)
        for i in range(12):
            tp(14.0, phase=1 if i == 0 else 2)
        lifted = now(); self.mouse.scroll(0, phase=4); time.sleep(0.004)
        for i in range(40):
            tp(float(max(1, round(20 * 0.92 ** i))), momentum=1 if i == 0 else 2)
        tp(0, momentum=3)
        time.sleep(1.0)
        rows, _ = rows_since(t0)
        after = [r for r in rows if r[0] >= lifted]
        furthest = min(range(len(after)), key=lambda i: after[i][1]) if after else 0
        back = home_after(rows, lifted)
        self.note(named(2, "lifted moving past its start, the momentum after: furthest, units; home after the lift, s"), (after and round(after[furthest][1], 1), back and round(back, 3)))
        self.ok(named(2, "lifted moving past its start, macOS's momentum after it: home once, with no fight"), bool(after) and back is not None and back < 1.0 and not swings(after[furthest:]) and not jumped(rows, lifted), f"{back} {[round(r[1], 1) for r in after[:40]]}")
        # 3. Thrown into its start by the momentum, cut short by fingers laid again while it comes back (no end of the momentum said), lifted without moving (Cancelled).
        t0 = begin(mid, where)
        tp(0, phase=128)
        for i in range(6):
            tp(8.0, phase=1 if i == 0 else 2)
        tp(0, phase=4)
        for i in range(25):
            tp(float(max(1, round(30 * 0.94 ** i))), momentum=1 if i == 0 else 2)
        tp(0, phase=128)
        time.sleep(0.15)
        lifted = now(); tp(0, phase=8)
        time.sleep(1.2)
        rows, _ = rows_since(t0)
        back = home_after(rows, lifted)
        self.note(named(3, "the momentum cut short at its start: furthest past it, units; home after the fingers lifted, s"), (round(min([r[1] for r in rows] or [0]), 1), back and round(back, 3)))
        self.ok(named(3, "the momentum cut short by fingers laid and lifted without moving: home, at rest"), bool(rows) and back is not None and back < 0.8, f"{back} {rows[-1] if rows else None}")
        # 4. Fingers resting on the trackpad, lifted without moving (MayBegin, Cancelled): nothing moves.
        t0 = begin(rest, where)
        tp(0, phase=128)
        time.sleep(0.2)
        tp(0, phase=8)
        time.sleep(0.4)
        rows, _ = rows_since(t0)
        self.ok(named(4, "fingers resting and lifted without moving move nothing"), bool(rows) and all(abs(r[1] - rest) < 0.01 for r in rows) and not rows[-1][3], str(sorted({round(r[1], 1) for r in rows})[:6]))
        # 5. The pointer leaves the page mid-gesture: the rest of the gesture, its end included, goes to the window under it (the game's).
        t0 = begin(0, where)
        tp(0, phase=128)
        for i in range(20):
            tp(10.0, phase=1 if i == 0 else 2)
        w, h = self.answer("client", "client")
        x, y = self.mouse.where()
        self.mouse.move(20, y, 20 - x, 0); time.sleep(0.05)
        for i in range(5):
            tp(10.0, phase=2)
        last = now(); tp(0, phase=4)
        time.sleep(1.6)
        rows, _ = rows_since(t0)
        back = home_after(rows, last)
        self.note(named(5, "the pointer left the page mid-gesture: past its start by, units; home after the gesture's last event, s"), (round(-min([r[1] for r in rows] or [0]), 1), back and round(back, 3)))
        self.ok(named(5, "the pointer left the page mid-gesture: the list does not rest stretched"), bool(rows) and min(r[1] for r in rows) < -10 and back is not None and back < 1.0 and not jumped(rows, last), f"{back}")
        # 10. Pulled past its start and nothing more at all: no lift, no end (it went to the game's window under the pointer, or never came).
        t0 = begin(0, where)
        tp(0, phase=128)
        for i in range(20):
            tp(10.0, phase=1 if i == 0 else 2)
        last = now()
        time.sleep(1.5)
        rows, _ = rows_since(t0)
        back = home_after(rows, last)
        self.note(named(10, "no end at all: past its start by, units; home after the last event, s"), (round(-min([r[1] for r in rows] or [0]), 1), back and round(back, 3)))
        self.ok(named(10, "no end at all: home within a second of the last event, at each frame"), bool(rows) and min(r[1] for r in rows) < -10 and back is not None and back < 1.1 and not jumped(rows, last), f"{back}")
        # 11. The last guard: stretched 80 units past its start and held there by fingers of which nothing more is heard (forced by the lab).
        t0 = begin(0, where)
        self.tell("stretch 80")
        forced = now()
        time.sleep(1.5)
        rows, _ = rows_since(t0)
        back = home_after(rows, forced)
        self.note(named(11, "forced stretched, nothing more heard: home after, s"), back and round(back, 3))
        self.ok(named(11, "forced stretched with nothing more heard of it: home within a second, at each frame"), bool(rows) and min(r[1] for r in rows) < -60 and back is not None and back < 1.1 and not jumped(rows, forced), f"{back} {min([r[1] for r in rows] or [0])}")


    def quick_menu(self):
        self.game.say("show qm")
        self.game.say("free")
        time.sleep(0.15)
        since = len(self.desk.lines)
        self.tap("esc")
        quick, took = self.doing(lambda d: d["open"] == "QuickMenu" and len(d["shown"]) >= 6, 4, since)
        if self.ok("Esc with VRChat's Quick Menu up brings the wing", quick is not None, str(took)):
            self.note("from Esc to the wing, seconds", round(took, 3))
            time.sleep(0.6)
            self.save("wing")
            heard, at = len(self.game.lines), len(self.log.read_text())
            if self.free:
                points, seen = self.doing(lambda d: d["mouse"] and d["pointer"] == "Free" and not d["held"] and not d["keyboard"], 2)
                self.ok("the mouse is the person's, with no key, and the keyboard the game's", points is not None, str(seen))
            else:
                self.tell("press option")
                points, _ = self.doing(lambda d: d["pointing"] and d["keyboard"], 2)
                self.ok("Left Option points at the wing", points is not None)
            self.ok("a tile is under the pointer", self.over("WingAll") is True and self.doing(lambda d: d["catching"] == 1, 2)[0] is not None)
            if self.free:
                time.sleep(0.3)
                self.ok("macOS shows its own arrow over it", self.mouse.cg.CGCursorIsVisible())
                self.note("processor with the mouse still over a tile, % of a core", round(self.cpu(4), 2))
            if not self.mouse.allowed:
                self.note("macOS does not let this program click", "the clicks are events of our own, which raise no window")
            self.click()
            page, _ = self.doing(lambda d: d["sheet"], 3)
            self.ok("a click on a tile opens its page", page is not None)
            self.page_shows("All tools' tile")
            for zone in ("WingYouTube", "WingInstances", "WingTalk", "WingWorlds"):
                if self.over(zone) is True:
                    time.sleep(0.15); self.click()
                    self.page_shows(zone)
            # The tabs are on the page's head, which is the panel behind the page: a click raises it.
            tabs = 0
            for action in ("Pictures", "Page(Instances)", "Page(YouTube)", "Social", "Worlds", "All"):
                if self.over("SheetBack", action) is True:
                    tabs += 1
                    time.sleep(0.15); self.click()
                    self.page_shows(f"the tab {action}")
            self.ok("the page's head has its tabs", tabs >= 3, str(tabs))
            if self.free:
                self.ok("no click of these reached the game", not any(l.startswith("button") for _, l in self.game.lines[heard:]), str([l for _, l in self.game.lines[heard:] if l.startswith("button")][:3]))
                # YouTube's page is typed in as it opens, and only it takes the keyboard. (All tools is up, the last tab clicked.)
                away, seen = self.doing(lambda d: d["sheet"] and d["mouse"] and not d["held"], 3)
                self.ok("a page with nothing to type in leaves the game its keyboard", away is not None, str(seen))
                time.sleep(0.5)
                heard, at = len(self.game.lines), len(self.log.read_text())
                self.ok("YouTube's tile is there", self.over("WingYouTube") is True)
                self.click()
                page, seen = self.doing(lambda d: d["sheet"] and d["keyboard"], 3)
                self.ok("a text field takes the keyboard", page is not None and bool(self.game.wait(lambda l: l == "focus 0", 2, heard)), str(seen))
                since = len(self.desk.lines)
                self.tell("type 0")
                self.ok("what is typed goes there", bool(self.desk.wait(lambda l: '"typed Text' in l, 2, since)))
                heard = len(self.game.lines)
                self.over("WingWorlds"); self.click()
                away, seen = self.doing(lambda d: d["sheet"] and d["mouse"] and not d["held"], 3)
                self.ok("left, the game has its keyboard again at once, the page still up", away is not None and bool(self.game.wait(lambda l: l == "focus 1", 2, heard)), str(seen))
                self.ok("YouTube's again", self.over("WingYouTube") is True)
                self.click()
                self.doing(lambda d: d["keyboard"], 3)
                # A click on the game, beside everything of ours: its keyboard, at once, the field still up.
                heard = len(self.game.lines)
                client = self.answer("client", "client")
                if not self.ok("the panel loop answers after the text field opens", bool(client), str(self.desk.p.poll())):
                    return
                w, h = client
                x, y = self.mouse.where()
                self.mouse.move(8, h / self.scale() - 8, 8 - x, 8 - y)
                time.sleep(0.15)
                self.click()
                back, seen = self.doing(lambda d: d["sheet"] and not d["keyboard"] and not d["held"], 3)
                self.ok("a click on the game gives it the keyboard, with the field still up", back is not None and bool(self.game.wait(lambda l: l == "focus 1", 2, heard)), str(seen))
                self.ok("the game heard that click, or another program's window lay there", "another program's window" in self.notes or bool(self.game.wait(lambda l: l == "button 0 1" or l.startswith("button"), 2, heard)))
                self.over("Takeover"); self.click()
                again, seen = self.doing(lambda d: d["sheet"] and d["keyboard"], 3)
                self.ok("and a press on the page takes it again", again is not None, str(seen))
            else:
                self.tell("let go option")
                time.sleep(0.4)
                page, _ = self.doing(lambda d: d["sheet"] and d["keyboard"], 1)
                self.ok("the page keeps the mouse once the key is let go", page is not None)
            time.sleep(0.5)
            self.save("page")

            # Another app in front, the game still on the screen: the parts stay with it, under what covers it.
            heard = len(self.game.lines)
            subprocess.run(["open", "-a", "Finder"])
            self.game.wait(lambda l: l == "deactivated", 4, heard)
            away, seen = self.doing(lambda d: not d["held"] and d["catching"] == 0 and d["shown"], 3)
            self.ok("another app in front: nothing is held, the parts stay", away is not None, str(seen))
            time.sleep(0.8)
            order = self.answer("order", "order")
            names = [w[0] for w in order if w[1] == 0]
            n = len([x for x in names if x == "ours"])
            self.ok("the parts lie right above the game's window, at the ordinary level", n > 0 and names[-1] == "game" and names[-1 - n:-1] == ["ours"] * n and all(w[1] == 0 for w in order if w[0] == "ours"), str(order[-12:]))
            since = len(self.desk.lines)
            self.tap("r")
            time.sleep(0.3)
            still, _ = self.doing(lambda d: d["open"] == "QuickMenu", 1)
            self.ok("a key pressed in another app is not the game's", still is not None)
            self.note("processor with parts up behind another app, % of a core", round(self.cpu(5), 2))
            subprocess.run(["open", str(self.app)])
            front, seen = self.doing(lambda d: d["shown"] and d["keyboard"], 5)
            self.ok("the game back in front: the page has the mouse again", front is not None, str(seen))
            # (the engine raises its window a moment after it comes in front; ours follow at their next look at it)
            time.sleep(0.3)
            order = self.answer("order", "order")
            self.ok("and the parts are above its full-screen level again", all(26 <= w[1] <= 31 for w in order if w[0] == "ours") and any(w[0] == "ours" for w in order), str(order))

            # The process ended while it holds the keyboard: the game has it again by itself.
            heard = len(self.game.lines)
            if self.a.keep:
                (self.tmp / "quick.log").write_text("".join(f"{at:.3f} {line}\n" for at, line in self.desk.lines))
            self.desk.p.send_signal(signal.SIGKILL)
            self.ok("killed while it holds the keyboard, the game has it again", bool(self.game.wait(lambda l: l == "focus 1", 2, heard)))
            self.desk.end()
            self.start_desk()
            back, took = self.doing(lambda d: d["open"] == "QuickMenu" and d["shown"], 6)
            self.ok("started again (as the service does), it finds the menu that is up", back is not None, str(took))
            if self.free:
                self.over("WingYouTube"); self.click()
            else:
                self.tell("press option")
            self.ok("the keyboard is ours", self.doing(lambda d: d["keyboard"], 3)[0] is not None)
            heard = len(self.game.lines)
            self.tell("hang")
            began = time.time()
            freed = self.game.wait(lambda l: l == "focus 1", 5, heard)
            self.ok("hung while it holds the keyboard, it ends itself and the game has it again", bool(freed), f"{time.time() - began:.1f} s")
            self.note("from hanging to the game's keyboard back, seconds", round(time.time() - began, 2))
            self.desk.end()
            self.start_desk()
            self.doing(lambda d: d["open"] == "QuickMenu" and d["shown"], 6)

            # Put away in the Dock and back.
            self.game.say("hide")
            gone, seen = self.doing(lambda d: not d["shown"] and not d["looking"] and not d["held"], 5)
            self.ok("the game minimised: nothing shows, nothing is looked for", gone is not None, str(seen))
            self.game.say("unhide")
            subprocess.run(["open", str(self.app)])
            back, seen = self.doing(lambda d: d["open"] == "QuickMenu" and d["shown"], 8)
            self.ok("back from the Dock, with its menu still up, the parts come back", back is not None, str(seen))
            self.tell("hide-menus")
            off, _ = self.doing(lambda d: not d["shown"], 3)
            self.ok("turned off in Settings: the parts go", off is not None)

    # ---- a 3D capture, seen in the overlay
    def screen(self, name, seconds=0):
        """What the whole screen shows, as macOS composes it (the 3D view is drawn straight to it: the lab's own `save` has only the page around it). A film with `seconds`,
        given back running."""
        if not self.a.pictures:
            return None
        os.makedirs(self.a.pictures, exist_ok=True)
        to = f"{self.a.pictures}/{name}" + (".mov" if seconds else ".png")
        # (a film is not written over another)
        if os.path.exists(to):
            os.remove(to)
        if not seconds:
            subprocess.run(["screencapture", "-x", to])
            return None
        return subprocess.Popen(["screencapture", "-x", "-v", f"-V{seconds}", to], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def view(self):
        """The 3D view's own numbers: {"view": .., "footprint_mb": .., "clock": ..}."""
        since = len(self.desk.lines)
        self.desk.say("view")
        def found(line):
            try:
                said = json.loads(line)
            except ValueError:
                return None
            return said if "footprint_mb" in said else None
        return self.desk.wait(found, 3, since) or {"view": None, "footprint_mb": None}

    def drag(self, seconds, dx=0.22, dy=0.06):
        """The page's 3D view held by the left button and moved round, back and forth, for so long; let go of at rest."""
        rect = [self.answer(f"place Takeover {fx} {fy}", "place") for fx, fy in ((0.45, 0.5), (0.45 + dx, 0.5 + dy))]
        if None in rect:
            return False
        (x0, y0), (x1, y1) = rect
        self.mouse.move(x0, y0); time.sleep(0.1)
        # (the lab's keyboard is a stand-in: what the button does is said to it too)
        self.tell("button down"); self.mouse.button_at(1, x0, y0)
        began = time.time()
        while (t := time.time() - began) < seconds:
            k = 0.5 - 0.5 * math.cos(t * 2.2)
            self.mouse.button_at(6, x0 + (x1 - x0) * k, y0 + (y1 - y0) * k)
            time.sleep(0.008)
        time.sleep(0.15)
        self.tell("button up"); self.mouse.button_at(2, *self.mouse.where())
        return True

    def capture(self, base):
        """A capture opened from its tile, turned by the mouse, brought closer by scroll and pinch, and closed, over the game."""
        folder = self.tmp / "captures"
        # (a copy: the original is never opened here)
        shutil.copytree(self.a.session, folder / "session-check")
        before = self.view()["footprint_mb"]
        self.note("the overlay's memory before, MB", before)
        self.tell(f"captures {folder}")
        open_, took = self.open_wheel()
        if not self.ok("the wheel's tiles open", open_ is not None, str(took)):
            return
        self.answer("sheet Pictures", "sheet")
        time.sleep(1.5)
        # (the page's own fonts, pictures and windows are there by now: what comes on top is the view's)
        before = self.view()["footprint_mb"]
        self.note("with the gallery open, MB", before)
        opened = None
        for _ in range(60):
            opened = self.answer("capture any", "capture")
            if opened is not None:
                break
            time.sleep(0.25)
        if not self.ok("its tile is in the gallery and opens it", opened is not None):
            return
        began, first = time.time(), None
        while time.time() - began < 60:
            first = self.view()
            if first["view"] and first["view"]["frames"] > 0:
                break
            time.sleep(0.05)
        shown = first and first["view"]
        if not self.ok("the capture is drawn in the overlay", bool(shown) and shown["frames"] > 0, str(first)):
            self.screen("capture-not-shown")
            return
        self.note("from its tile to its first picture, seconds", round(time.time() - began, 2))
        self.note("the view", shown)
        self.ok("straight to the screen, not picture by picture", shown["straight"])
        time.sleep(1.2)
        self.screen("capture-open")
        top = self.answer("place Takeover 0.5 0.5", "place")
        if not self.ok("its page is on the screen", bool(top)):
            return
        self.mouse.move(*top); time.sleep(0.2)
        if not self.mouse.allowed or self.answer("top", "top") != "ours":
            self.failed.append("no real mouse over the page (its permission, or another window over it)")
            return
        # Turned by the mouse, for four seconds, with the game going on behind.
        film = self.screen("capture-turned", 12)
        time.sleep(1.0)
        was, heard = self.view(), len(self.game.lines)
        turning = threading.Thread(target=self.drag, args=(4.0,))
        turning.start()
        rate, zero = self.shown_rate(2.5)
        turning.join()
        now = self.view()
        drawn = now["view"]["frames"] - was["view"]["frames"]
        seconds = now["clock"] - was["clock"]
        self.note("while it is turned: pictures of it a second", round(drawn / seconds, 1))
        self.note("a picture of it takes, ms (mean, longest so far)", (round((now["view"]["total_ms"] - was["view"]["total_ms"]) / max(1, drawn), 2), round(now["view"]["longest_ms"], 1)))
        self.note("while it is turned: frames of the game shown a second", round(rate, 1))
        self.ok("it turns with the mouse, smoothly", drawn / seconds > 40, f"{drawn} in {seconds:.1f} s")
        self.ok("the game's frames go on behind it", rate > 0.9 * base and zero == 0, f"{rate} of {base}, {zero}")
        self.ok("no press of it reaches the game", not any(l.startswith("button") for _, l in self.game.lines[heard:]))
        self.note("the overlay's memory with it open, MB", now["footprint_mb"])
        # Closer by the trackpad's scroll, then by a pinch.
        for what, act in (("scroll", lambda: [self.mouse.scroll(14, phase=1 if i == 0 else 2) or time.sleep(0.016) for i in range(24)] and self.mouse.scroll(0, phase=4)), ("pinch", lambda: self.tell("pinch 0.25"))):
            was = self.view()["view"]["frames"]
            act(); time.sleep(0.8)
            self.ok(f"a {what} moves it", self.view()["view"]["frames"] > was)
            self.screen(f"capture-{what}")
        if film:
            film.wait(20)
        # Left alone it looks slowly around by itself.
        time.sleep(4.5)
        was = self.view()["view"]["frames"]
        time.sleep(2.0)
        rests = self.view()["view"]["frames"] - was
        self.note("left alone, pictures of it a second", round(rests / 2, 1))
        self.tell("full"); time.sleep(1.0)
        self.screen("capture-full")
        self.tell("full"); time.sleep(0.5)
        closed, seen = self.close_menu()
        self.ok("the menu closed takes it along", closed is not None and self.view()["view"] is None, str(seen))
        time.sleep(3.0)
        after = self.view()["footprint_mb"]
        self.note("the overlay's memory 3 s after, MB", after)
        held = now["footprint_mb"] - before
        self.ok("its graphics memory is given back", held < 40 or after - before < 0.35 * held, f"{before} before, {now['footprint_mb']} open, {after} after")

    def end(self):
        for p in (self.desk, self.game):
            if p:
                p.say("quit")
        time.sleep(0.6)
        for p in (self.desk, self.game, self.camera_man):
            if p:
                p.end()
        if self.wsd_pid:
            try:
                os.kill(self.wsd_pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
        err = (self.tmp / "desk.err")
        if err.exists() and err.read_text().strip():
            print("the overlay's own words:\n" + "\n".join(err.read_text().splitlines()[-12:]))
        if self.a.keep:
            for name, proc in (("desk", self.desk), ("game", self.game)):
                if proc:
                    (self.tmp / f"{name}.log").write_text("".join(f"{at:.3f} {line}\n" for at, line in proc.lines))
            print("kept", self.tmp)
        else:
            shutil.rmtree(self.tmp, ignore_errors=True)

def main():
    p = argparse.ArgumentParser()
    p.add_argument("--render-percent", type=int, default=100)
    p.add_argument("--force", action="store_true")
    p.add_argument("--idle", type=int, default=120, help="seconds nobody must have used this Mac for")
    p.add_argument("--keep", action="store_true")
    p.add_argument("--pictures", help="a folder for pictures of the parts as they lie")
    p.add_argument("--no-channel", action="store_true", help="as if the engine's word of the pointer were not there")
    p.add_argument("--films", help="with --only translate: a folder for the films' pictures and numbers")
    p.add_argument("--fps", default="17,30,60", help="with --only translate: the game's frames a second, one film each")
    p.add_argument("--moves", default="slow,turn,fast,walk,nod", help="with --only translate: how the camera moves (game.c)")
    p.add_argument("--wsd")
    p.add_argument("--headers", default=os.path.expanduser("~/.orbiters-forks/src/voile-lkd/wsd"))
    p.add_argument("--app", default=str(REPO / "target/debug/orbiters-desktop"))
    p.add_argument("--only", choices=["hands", "camera", "quick", "capture", "translate", "together"], help="together: translation on while a 3D capture (a copy of --session's) is on its page and while the camera's tools are up (needs what translate needs). capture: only a 3D capture (a copy of --session's) opened in the overlay, turned, brought closer and closed. translate: translations over a room that turns, filmed (needs --films, ORBITERS_TRANSLATE_MODELS and ORBITERS_ONNXRUNTIME). quick: the Quick Menu and keyboard handoff. camera: only the camera tools and the pictures cell. hands: only what a person's trackpad and held button do to the lists of the pages (every list a trackpad scrolls; about 2 min)")
    p.add_argument("--session", help="the 3D capture --only capture copies and opens: a folder of Orbiters/Sessions")
    a = p.parse_args()
    if a.only in ("capture", "together") and not (a.session and os.path.isdir(a.session)):
        sys.exit(f"--only {a.only} needs --session FOLDER, a 3D capture")
    # The check builds nothing: an app older than its sources would be filmed as if it were them (2026-12-22: three films of a fix that was not in them).
    app = pathlib.Path(a.app)
    if a.app == p.get_default("app"):
        if not app.is_file():
            sys.exit(f"{app} is not there: cargo build -p orbiters-desktop")
        newest = max((f for c in ("orbiters-desktop", "orbiters-translate", "orbiters-core") for f in (REPO / "crates" / c / "src").rglob("*.rs")), key=lambda f: f.stat().st_mtime)
        if newest.stat().st_mtime > app.stat().st_mtime:
            sys.exit(f"the app was built before {newest.relative_to(REPO)} changed: cargo build -p orbiters-desktop")
    if not a.force and idle() < a.idle:
        sys.exit(f"somebody used this Mac {idle():.0f} s ago: not started (--force)")
    if locked():
        sys.exit("the screen is locked: not started")
    # (the display must not go to sleep, nor the screen lock, half way)
    awake = subprocess.Popen(["caffeinate", "-d", "-w", str(os.getpid())])
    c = Check(a)
    def watch():
        # (an idle time that went back: a key, the mouse, the trackpad)
        was = idle()
        while True:
            time.sleep(0.5)
            now = idle()
            if now < was and time.time() - c.mouse.at > 2:
                print("somebody uses this Mac: ended", flush=True)
                _thread.interrupt_main()
                return
            was = now
    if not a.force:
        threading.Thread(target=watch, daemon=True).start()
    try:
        c.run()
    except KeyboardInterrupt:
        c.failed.append("ended before it was done")
    finally:
        c.end()
    if locked():
        c.failed.append("the screen was locked meanwhile")
    awake.kill()
    print(f"\n{'FAILED: ' + '; '.join(c.failed) if c.failed else 'all passed'}")
    sys.exit(1 if c.failed else 0)

if __name__ == "__main__":
    main()
