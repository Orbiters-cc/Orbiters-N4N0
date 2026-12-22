"""The avatar list of wear.wear, against a stand-in menu (no sandbox): the laser is off the list whenever it is read, and a tile at the
list's top edge is clicked below the page's title. Run: python test_wear_list.py"""
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import wear  # noqa: E402


class Menu:
    """Two list pages; the avatar is on the second, at its top edge. A page read while the laser is on it hides the avatar's name."""

    def __init__(self, page):
        self.page, self.on_list, self.clicked, self.scrolls = page, False, None, 0

    def call(self, owner, args, **_):
        if args["action"] == "pose" and args["device"] == "right":
            self.on_list = False
        elif args["action"] == "point":
            self.on_list = True
        elif args["action"] == "input" and args["input"] == "stick_y":
            self.scrolls += 1
            self.page = max(0, self.page + (1 if args["value"] < 0 else -1))
        return {}


def main(page=0, **known):
    menu = Menu(page)
    box = (600, 600, 1500, 1200)
    wear.time.sleep = lambda s: None
    wear.open_main_menu = lambda eye, *a, **k: (None, None, box)
    wear.rebox = lambda small, b: b
    wear.Eye.capture = lambda self, name, keep=True: (None, None)
    wear.laser_end = lambda small: None

    def read(self, small, native, b, name, need):
        if name.startswith("wear-4"):
            hidden = menu.on_list
            return [("SDK: Other", 0.4, 0.3)] if menu.page == 0 else [("SDK: a tile" if hidden else "SDK: PlayerB1217", 0.4, 0.10)]
        return [("SDK Test Avatars", 0.12, 0.5), ("SDK Test Avatars", 0.4, 0.05)]

    def click(self, b, rel, name, *a, **k):
        if name == "wear-5-tile":
            menu.clicked = rel
            raise wear.WearError("clicked")
        return None, None
    wear.Eye.read, wear.Eye.click = read, click
    with tempfile.TemporaryDirectory() as d:
        try:
            wear.wear(menu.call, "t", Path(d), "SDK: PlayerB1217", lambda *a: None, [1, 0, 0, 0], [0, 1, 0], [0, 1, 0], [0, 1.6, 0], **known)
        except wear.WearError as error:
            assert str(error) == "clicked", error
    assert menu.page == 1, menu.page
    assert menu.clicked == (0.4, wear.TILE_TOP), menu.clicked
    # Read where VRChat left the list before anything scrolls it.
    assert page == 0 or menu.scrolls == 0, menu.scrolls
    print("wear list PASSED", page, known)


main()
main(top=2, blind=1, sdk_lower=0.052, tile="PlayerB1217")
main(page=1, top=2, blind=1, sdk_lower=0.052, tile="PlayerB1217")
