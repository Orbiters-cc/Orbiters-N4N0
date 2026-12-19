"""Offline checks of preflight.py's readers (no sandbox needed): python -m pytest -q test_preflight.py  (or python test_preflight.py)"""
import tempfile
from pathlib import Path

import preflight as p


def test_log_tail_across_rotation():
    with tempfile.TemporaryDirectory() as d:
        cur, old = Path(d) / "vr-test.log", Path(d) / "vr-test.old.log"
        cur.write_text("a\n" * 10)
        t = p.LogTail(d)
        with open(cur, "a") as f:
            f.write("2026-12-06T10:53:07Z panels: may show (x)\n")
        assert t.lines("panels: may show")
        # rotation: the current file becomes .old, a new short file starts
        cur.replace(old)
        cur.write_text("2026-12-06T10:53:08Z buttons: y\n")
        assert t.lines("panels: may show") and t.lines("buttons:")


def test_world_of_entering_before_joining():
    with tempfile.TemporaryDirectory() as d:
        log = Path(d) / "output_log.txt"
        log.write_text("2026.12.06 11:52:54 Debug      -  [Behaviour] Entering Room: After The Rain\n"
                       "2026.12.06 11:52:54 Debug      -  [Behaviour] Joining wrld_3206c49c-a07f-4851-a9e5-1ddb00ef4af1:58271~private(usr_dfc96b2c-1aec-4775-9557-eef94a7f02c3)~region(eu)\n")
        joined, room, left = p.world_of(str(log))
        f = {"instance": joined, "room": room}
        assert room == "After The Rain" and p.world_problem(f, p.WORLD) is None
        with open(log, "a") as fh:
            fh.write("2026.12.06 12:00:00 Debug      -  [Behaviour] OnLeftRoom\n")
        joined, room, left = p.world_of(str(log))
        assert room is None and "not entered" in p.world_problem({"instance": joined, "room": room}, p.WORLD)


def test_panel_in_view():
    line = ("2026-12-06T11:56:44Z camera reckon: opened by the left hand ..., panel Matrix34 { m: [[0.92519325, -0.32830432, 0.19035187, 0.06388356], "
            "[0.0, 0.5015907, 0.8651051, 1.172315], [-0.37949646, -0.8003894, 0.4640683, -0.22959481]] }")
    (pos, dist, ang), why = p.panel_in_view(line)
    assert why is None and 0.4 < dist < 0.7 and ang < 40
    low = line.replace("1.172315", "0.3")   # a lowered hand laid it at the feet
    (pos, dist, ang), _ = p.panel_in_view(low)
    assert ang > 40 or dist > 1.2


def test_paths_and_avatar():
    assert str(p.fix_path("/c/Users/Enzo/.orbiters-build/vr-sandbox")).lower() == str(p.ROOT).lower()
    assert str(p.fix_path(r"C:\c\Users\Enzo\.orbiters-build\vr-sandbox")).lower() == str(p.ROOT).lower()


def test_worn_needs_vrchats_log_and_the_parameter():
    import os, wear
    with tempfile.TemporaryDirectory() as d:
        wear.VRCHAT_LOGS = Path(d)
        log = Path(d) / "output_log_2026-12-06_14-14-41.txt"
        log.write_text("2026.12.06 14:15:11 Debug      -  [Behaviour] Switching Orbiters to avatar Orbiters\n")
        created = os.path.getctime(log)
        live = {"/avatar/parameters/N4N0/Capture/Marks": {"TYPE": "T"}}
        q = lambda pid, path: (live.get(path), 1)
        # OSCQuery's /avatar/change echo is never read: only the log decides
        ok, why = wear.worn(q, 1, created, "SDK: M3 edge marks")
        assert not ok and "Orbiters" in why
        with open(log, "a") as f:
            f.write("2026.12.06 14:20:00 Debug      -  [Behaviour] Switching Orbiters to avatar SDK: M3 edge marks\n")
        assert wear.worn(q, 1, created, "SDK: M3 edge marks")[0]
        assert not wear.worn(lambda pid, path: (None, None), 1, created, "SDK: M3 edge marks", param_wait_s=0)[0]
        # the parameter arriving a moment after the switch is waited for
        calls = []
        def late(pid, path):
            calls.append(path)
            return ({"TYPE": "T"} if len(calls) >= 3 else None), 1
        assert wear.worn(late, 1, created, "SDK: M3 edge marks", param_wait_s=5)[0]


def test_the_plain_avatar_is_proven_by_its_own_parameter_and_no_n4n0():
    import os, wear
    with tempfile.TemporaryDirectory() as d:
        wear.VRCHAT_LOGS = Path(d)
        log = Path(d) / "output_log_2026-12-19_10-00-00.txt"
        log.write_text("2026.12.19 10:01:00 Debug      -  [Behaviour] Switching Orbiters to avatar SDK: Plain\n")
        created = os.path.getctime(log)
        plain = {"/avatar/parameters/Plain/Here": {"TYPE": "f"}}
        assert wear.worn(lambda pid, path: (plain.get(path), 1), 1, created, "SDK: Plain", param_wait_s=0)[0]
        # without its own parameter (the default avatar, or the log alone): not proven
        assert not wear.worn(lambda pid, path: (None, None), 1, created, "SDK: Plain", param_wait_s=0)[0]
        # with N4N0's parameters too: not the plain avatar
        kit = dict(plain, **{"/avatar/parameters/N4N0/Capture/Marks": {"TYPE": "T"}})
        ok, why = wear.worn(lambda pid, path: (kit.get(path), 1), 1, created, "SDK: Plain", param_wait_s=0)
        assert not ok and "N4N0/Capture/Marks" in why, why


def test_menu_panel_and_patterns():
    import cv2, wear
    shots = Path(r"C:/Users/Enzo/.orbiters-build/night-1119/batch-1206/anchor/shots")
    for n in ("auto1-avatars", "auto2-sdk", "auto3-tile"):
        small = cv2.resize(cv2.imread(str(shots / f"{n}-small.jpg")), (wear.W, wear.H))
        box = wear.main_box(small)
        assert box and abs(box[0] - 632) < 6 and abs(box[1] - 620) < 6 and abs(box[2] - 1560) < 6, (n, box)
        assert wear.quick_box(small) is None or wear.quick_box(small) != box
        # the measured places land on SDK Test Avatars / the Avatars tab of the 13:55 pictures
        x, y = wear.to_px(box, wear.REL["sdk"])
        assert abs(x - 735) < 25 and abs(y - 1097) < 25, (x, y)
        h = wear.homography(small, small, box)
        assert h is not None and abs(h[0][2]) < 2 and abs(h[1][2]) < 2
    short, rx = wear.tile_pattern("SDK: M3 edge marks")
    import re
    assert short == "M3 edge marks"
    for t in ("SDK: M3 edge marks", "SDK: M3 edge", "edge marks"):
        assert re.search(rx, t, re.I), t
    for t in ("SDK: M2 world anchor", "SDK: M8c a"):
        assert not re.search(rx, t, re.I), t


if __name__ == "__main__":
    for name, fn in list(globals().items()):
        if name.startswith("test_"):
            fn()
            print("ok", name)
