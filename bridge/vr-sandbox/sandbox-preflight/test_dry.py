"""Offline dry run of wear.wear() against a fake sandbox that serves regress/ pictures (no VRChat, no sandbox turn).
The fake draws the right laser ending where it was aimed, so aims converge; menu pages follow the clicks. It cannot prove OCR
on live native pictures (the 13:55 main menu pictures are quarter size), so the tile step is expected to stop with a
WearError naming what it read, never a crash. Also checks menu_seen() on every labelled picture.
  python test_dry.py
"""
import json
import sys
import tempfile
import time
from pathlib import Path

import cv2

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import wear  # noqa: E402

R = HERE / "regress"


class FakeSandbox:
    def __init__(self, start, old_controller=False):
        self.old = old_controller    # a controller started before sandbox.py 36580ad8 refuses menu: double
        self.page = start            # regress picture now shown
        self.pointed = None
        self.last_press = None
        self.log = []

    def call(self, owner, args, timeout=None):
        a = args["action"]
        self.log.append(a if a != "input" else f"input {args['input']}")
        if a == "point":
            self.pointed = tuple(args["pixel"])
        elif a == "input" and args["input"] == "trigger":
            self.click()
        elif a == "menu" and args["menu"] == "double":
            if self.old:
                raise RuntimeError("menu must be quick, wheel or close")
            self.page = "main-auto1" if self.page[:2] == "01" else "01"
        elif a == "menu":   # a Quick Menu closes on one press; from nothing, two quick presses open the main menu
            now = time.monotonic()
            if self.page[:2] in ("02", "05"):
                self.page = "01"
            elif self.page[:2] == "01" and self.last_press and now - self.last_press < 0.6:
                self.page = "main-auto1"
            self.last_press = now
        elif a == "capture":
            im = cv2.imread(str(R / self.file()))
            b, g, r = im[..., 0].astype(int), im[..., 1].astype(int), im[..., 2].astype(int)
            im[(r < 60) & (g > 150) & (b > 100)] = (30, 30, 30)   # the laser recorded in the picture goes; ours is drawn
            if self.pointed:
                x, y = int(self.pointed[0] - 6), int(self.pointed[1] + 4)   # a small systematic laser offset
                cv2.line(im, (1580, 1700), (x, y), (170, 230, 0), 6)
            cv2.imwrite(args["output_prefix"] + "-left.png", im)
            cv2.imwrite(args["output_prefix"] + "-right.png", im[:8, :8])
        return {}

    def file(self):
        return next(p.name for p in R.glob(self.page + "*.jpg"))

    def click(self):
        # any main menu click -> the SDK Test Avatars page
        if self.page.startswith("main"):
            self.page = "main-auto2"


def test_labels():
    """wear.menu_seen on the head-35-deg-down pictures; the sandbox's neutral check (sandbox.menu_panel_share, head level,
    a Quick Menu cut by the frame's bottom) on all of them, level-* included."""
    labels = json.loads((R / "labels.json").read_text())
    for name, want in labels.items():
        if not name.startswith("level-"):
            got = wear.menu_seen(cv2.imread(str(R / name)))
            assert got == want, (name, want, got)
    sys.path.insert(0, r"C:\Users\Enzo\.t3\worktrees\Orbiters-N4N0\t3-216c70a0-67feda7583215d77\bridge\vr-sandbox")
    import sandbox
    for name, want in labels.items():
        assert (sandbox.menu_panel_share(str(R / name)) > 0.5) == (want != "nothing"), (name, want)
    print("ok labels", len(labels), "(wear.menu_seen and sandbox.menu_panel_share)")


def test_laser_end_split_beam():
    """Live 18:28: the beam from just below the eye splits into colour components; its end is the dot on 'SDK Test Avatars'
    (730, 1108 native), not the end of the piece by the hand (1009, 1418)."""
    im = cv2.resize(cv2.imread(str(R / "laser-sdk-row-half.jpg")), (wear.W, wear.H))
    x, y = wear.laser_end(im)
    assert abs(x - 730) < 15 and abs(y - 1108) < 15, (x, y)
    print("ok laser end on a split beam", x, y)


def test_qm_avatars_from_groups():
    im = cv2.imread(str(R / "02-b1206_translate-vr-anchor_wear-1-0-look.jpg"))
    qm = wear.quick_box(im)
    with tempfile.TemporaryDirectory() as d:
        lines = [(t,) + wear.to_rel(qm, x, y) for t, x, y in wear.ocr_region(im, qm, Path(d))]
    av = wear.qm_avatars(lines)
    assert av, lines
    x, y = wear.to_px(qm, av[1:])
    assert abs(x - 1170) < 30 and abs(y - 860) < 30, (av, x, y)   # the Avatars label by eye: (1170, 860)
    print("ok qm avatars", av[0], round(x), round(y))


def test_dry_wear(old_controller=False):
    fake = FakeSandbox("02", old_controller)
    with tempfile.TemporaryDirectory() as d:
        t = time.monotonic()
        try:
            wear.wear(fake.call, "dry", Path(d), "SDK: M3 edge marks", lambda *x: print("   ", *x), [1, 0, 0, 0],
                      [-0.25, 1.2, -0.35], [0.25, 1.2, -0.35], [0, 1.65, 0], scrolls=1, until=time.monotonic() + 240)
            outcome = "worn?!"
        except wear.WearError as error:
            outcome = f"WearError: {error}"
        print(f"ok dry wear{' (old controller)' if old_controller else ''} ({time.monotonic() - t:.0f} s): {outcome[:200]}")
        assert "main menu" not in outcome or "never read" in outcome
        assert fake.page.startswith("main-auto2"), fake.page   # it reached the SDK Test Avatars page
        assert not list(Path(d).glob("*.png")), "PNG frames left behind"


if __name__ == "__main__":
    test_labels()
    test_laser_end_split_beam()
    test_qm_avatars_from_groups()
    test_dry_wear()
    test_dry_wear(old_controller=True)
