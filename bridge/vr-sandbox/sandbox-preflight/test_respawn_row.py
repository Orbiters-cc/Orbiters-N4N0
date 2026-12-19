"""Regression (2026-12-07, near17): the Quick Menu's bottom row is found wherever the menu sits and whatever page is above
it. Fixtures in regress/respawn/ (Quick Menu pictures, 1584x1728 left eye):
  near17-035551/-035758/-035955: Launch Pad with the holiday banner, the menu high and farther (respawn failed live: the
    panel box held the upper page only);
  old-boardspot-021804, old-elsewhere-220646: the layout where 0.52 m pressed Respawn 7 of 7.
Positions checked by eye on the pictures. Runs Windows OCR (about 11 s a picture); touches no real folder.
  python -m unittest test_respawn_row -v"""
import sys
import tempfile
import unittest
from pathlib import Path

import cv2

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import respawn  # noqa: E402

FIX = HERE / "regress" / "respawn"
CASES = {  # picture: (Respawn x, y in the 1584 frame, row scale against ROW_CAL)
    "near17-035551.jpg": (988, 639, 0.735),
    "near17-035758.jpg": (988, 639, 0.735),
    "near17-035955.jpg": (988, 639, 0.735),
    "old-boardspot-021804.jpg": (980, 951, 1.0),
    "old-elsewhere-220646.jpg": (981, 950, 1.0),
}


class RowTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.folder = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_row_found(self):
        for name, (x, y, scale) in CASES.items():
            with self.subTest(name):
                row = respawn.find_row(cv2.imread(str(FIX / name)), None, self.folder)
                self.assertIsNotNone(row, name)
                self.assertLess(abs(row["x"] - x), 20, row)
                self.assertLess(abs(row["y"] - y), 15, row)
                self.assertLess(abs(row["scale"] - scale), 0.06, row)
                depth = respawn.CALIBRATED_DEPTH / row["scale"]
                self.assertTrue(0.45 < depth < 0.8, depth)

    def test_near17b_quick_menu_taken_for_main_menu(self):
        """near17b 05:49/05:51: pictures 1-0 nothing, 1-1 the Quick Menu (750 px wide at a slant, called 'main menu'
        live), 1-2 nothing, 1-3 the same. The open must take the row from 1-1 with ONE menu press (the one before it),
        even when the picture classifier says 'main menu' for it."""
        for t in ("054942", "055159"):
            with self.subTest(t):
                pics = [cv2.imread(str(FIX / f"near17b-{t}-1-{i}.jpg")) for i in range(4)]
                presses = []

                class FakeEye:
                    n = 0

                    def head_at(self, metres=0.0):
                        pass

                    def capture(self, name):
                        im = pics[min(FakeEye.n, 3)]
                        FakeEye.n += 1
                        return im, None

                def call(owner, req, timeout=None):
                    presses.append(req)
                    return {}

                real_seen = respawn.wear.menu_seen
                respawn.wear.menu_seen = lambda im: "nothing" if im is pics[0] else "main menu"
                real_sleep = respawn.time.sleep
                respawn.time.sleep = lambda s: None
                try:
                    row, _ = respawn.open_row(call, "test", self.folder, lambda m: None, [1, 0, 0, 0], FakeEye(),
                                              [0, 1.65, 0], None, 1)
                finally:
                    respawn.wear.menu_seen, respawn.time.sleep = real_seen, real_sleep
                self.assertEqual(len(presses), 1, presses)
                self.assertLess(abs(row["x"] - 981), 20, row)
                self.assertLess(abs(row["scale"] - 1.0), 0.06, row)

    def test_board_respawn_pickups_is_not_the_row(self):
        board = HERE / "state" / "board-view.jpg"   # the settings board's "Respawn Pickups", no menu open
        self.assertIsNone(respawn.find_row(cv2.imread(str(board)), None, self.folder))


if __name__ == "__main__":
    unittest.main()
