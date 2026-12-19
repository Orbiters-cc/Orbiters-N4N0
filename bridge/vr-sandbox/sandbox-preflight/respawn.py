"""Respawn the shared VRChat's avatar by its Quick Menu (2026-12-06): streams leave the avatar wherever they walked, and a
scripted walk from an unknown place finds nothing. Never a launch, a cold start or a VRChat close.

Path: head pitched -35 (the Quick Menu sits low by the left hand), one left menu press per look until the picture shows
the Quick Menu, its "Respawn" button read by OCR in its bottom row (11 of 11 Quick Menu pictures in regress/ read it;
else placed from "Home" or "Groups"), the right laser on it, trigger, any confirm dialog's Yes/Confirm, the menu closed by
picture. Proof: the level view at the start poses compared with the spawn reference (state/spawn-view.jpg); with no
reference yet, the view must have changed and the new one becomes the reference."""
import re
import time
from pathlib import Path

import wear

HERE = Path(__file__).resolve().parent
REFERENCE = HERE / "state" / "spawn-view.jpg"
SAME_PX, SAME_N = 4.0, 80   # the same place: features moved at most 4 px (median), at least 80 matched
# The Quick Menu held by the posed left hand (left eye, 1584x1728) and the depth whose beam ends on its Respawn button
# (7 of 7 readable presses 12-06/12-07, 12-13 px). The hands are posed relative to the head: the same in every place.
CALIBRATED_DEPTH = 0.52


class RespawnError(Exception):
    pass


def shift(a, b):
    """How far the scene moved between two level views at the same head pose: (median displacement in px of the ORB
    feature matches in the top 55% of the 1584x1728 frame, number of matches). The menus sit lower and are left out.
    12-06 live: the same place reads 0.0 px with 400-2100 matches; a correlation of grey thumbnails could not tell the
    spawn from 1-2 m away (0.78-0.87 either way: fog, light, the Quick Menu)."""
    import cv2
    import numpy as np
    def top(im):
        im = cv2.resize(im, (1584, 1728))
        return cv2.cvtColor(im[:int(1728 * 0.55)], cv2.COLOR_BGR2GRAY)
    orb = cv2.ORB_create(3000)
    ka, da = orb.detectAndCompute(top(a), None)
    kb, db = orb.detectAndCompute(top(b), None)
    if da is None or db is None:
        return None, 0
    good = [m[0] for m in cv2.BFMatcher(cv2.NORM_HAMMING).knnMatch(da, db, k=2) if len(m) == 2 and m[0].distance < 0.75 * m[1].distance]
    if len(good) < 8:
        return None, len(good)
    d = [float(np.hypot(*(np.array(kb[g.trainIdx].pt) - np.array(ka[g.queryIdx].pt)))) for g in good]
    return float(np.median(d)), len(good)


def same_place(a, b):
    px, n = shift(a, b)
    return px is not None and px <= SAME_PX and n >= SAME_N, px, n


def button(lines):
    """The Quick Menu's Respawn button in its panel units (regress/: Respawn (0.30-0.35, 0.45-0.47), Home 0.17 left of
    it, Groups (-0.06, +0.075) from it)."""
    r = wear.find(lines, r"Resp", where=lambda u, v: 0.2 < u < 0.5 and 0.35 < v < 0.6)
    if r:
        return f"read {r[0]!r}", r[1], r[2]
    h = wear.find(lines, r"^\W*Home\W*$", where=lambda u, v: 0.05 < u < 0.3 and 0.35 < v < 0.6)
    if h:
        return f"placed from 'Home' at ({h[1]:.2f}, {h[2]:.2f})", h[1] + 0.17, h[2]
    g = wear.find(lines, r"Groups", where=lambda u, v: 0.28 < u < 0.52 and 0.3 < v < 0.47)
    if g:
        return f"placed from 'Groups' at ({g[1]:.2f}, {g[2]:.2f})", g[1] - 0.06, g[2] + 0.075
    return None


ROW_WORDS = {"home": r"^\W*Home\W*$", "respawn": r"^\W*Resp\w*\W*$", "calibrate": r"^\W*Calib\w*\W*$",
             "safety": r"^\W*Safe\w*\W*$"}
# The row measured on the calibrated layout (regress/respawn/old-*.jpg, where 0.52 m pressed Respawn 7 of 7): centre
# distances in 1584-frame px from Respawn. Filled by row_calibration() from the fixture; constant here once measured.
# Home measured on the calibrated layout (old-* fixtures and the 12-07 04:49 live pictures: -102 px); Calibrate by near17's
# symmetric row (-75 / +75); Safety read live at ~190 px on the calibrated layout (04:49: Home+Safety gave 0.969, and the
# 0.54 m press missed twice). The scale is taken from the first of Home, Calibrate, Safety read: one measured pair.
ROW_CAL = {"home": -102.0, "calibrate": 102.0, "safety": 190.0}


def ocr_words_many(parts, folder):
    """Windows OCR of several (image, up) in ONE PowerShell (a start costs ~3 s): per part, words [(text, x, y, h)]
    (centres, height) in that image's pixels."""
    import cv2
    import json
    import subprocess
    folder.mkdir(parents=True, exist_ok=True)
    paths = []
    for i, (img, up) in enumerate(parts):
        p = folder / f"_ocr-row-{i}.png"
        cv2.imwrite(str(p), cv2.resize(img, None, fx=up, fy=up, interpolation=cv2.INTER_CUBIC))
        paths.append(p)
    script = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; " + "; ".join(
        f"[Console]::Out.WriteLine('#PART {i}'); & '{HERE / 'ocr.ps1'}' '{p}'" for i, p in enumerate(paths))
    try:
        r = subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script], capture_output=True,
                           text=True, encoding="utf-8", errors="replace", timeout=180, env=wear.CHILD_ENV)
    finally:
        for p in paths:
            p.unlink(missing_ok=True)
    out, cur = [[] for _ in parts], None
    for line in r.stdout.splitlines():
        if line.startswith("#PART "):
            cur = int(line[6:])
            continue
        try:
            d = json.loads(line)
        except ValueError:
            continue
        up = parts[cur][1]
        for w in d.get("words") or []:
            out[cur].append((w.get("t", ""), (w["x"] + w["w"] / 2) / up, (w["y"] + w["h"] / 2) / up, w["h"] / up))
    return out


def qmul(a, b):
    w1, x1, y1, z1 = a
    w2, x2, y2, z2 = b
    return [w1 * w2 - x1 * x2 - y1 * y2 - z1 * z2, w1 * x2 + x1 * w2 + y1 * z2 - z1 * y2,
            w1 * y2 - x1 * z2 + y1 * w2 + z1 * x2, w1 * z2 + x1 * y2 - y1 * x2 + z1 * w2]


def look(quat, pitch_deg, yaw_deg):
    """The head turned from `quat` by yaw (left +, about the world's up) and pitch (up +, about its own right)."""
    import math
    p, y = math.radians(pitch_deg) / 2, math.radians(yaw_deg) / 2
    return qmul([math.cos(y), 0.0, math.sin(y), 0.0], qmul(quat, [math.cos(p), math.sin(p), 0.0, 0.0]))


def find_row(small, native, folder):
    """The Quick Menu's bottom row (Home / Respawn / Calibrate / Safety) anywhere in the view, whatever page sits above it
    (near17 2026-12-07: Launch Pad with a holiday banner, the menu high and right: the panel box found its upper part only).
    Respawn must have a row neighbour on its line (the settings board's "Respawn Pickups" has none). Returns
    {"x", "y", "scale", "how", "words"} in 1584-frame px (scale: the row's size against ROW_CAL), or None."""
    import numpy as np
    img = native if native is not None else small
    sx, sy = img.shape[1] / wear.W, img.shape[0] / wear.H
    # the row's labels are ~8 px tall in the 1584 frame: the whole frame at once loses them (2 of 5 fixtures); read in
    # overlapping tiles (560 px, 180 px overlap, the bottom 12 % with the hands left out) magnified to ~3000 px
    words = []
    tile, step = int(560 * sx), int(380 * sx)
    ys = list(range(0, max(1, int(img.shape[0] * 0.88) - tile) + 1, step)) or [0]
    xs = list(range(0, max(1, img.shape[1] - tile) + 1, step))
    if xs[-1] + tile < img.shape[1]:
        xs.append(img.shape[1] - tile)
    if ys[-1] + tile < int(img.shape[0] * 0.88):
        ys.append(int(img.shape[0] * 0.88) - tile)
    corners = [(x0, y0) for y0 in ys for x0 in xs]
    found = ocr_words_many([(img[y0:y0 + tile, x0:x0 + tile], 3000 / tile) for x0, y0 in corners], folder)
    for (x0, y0), ws in zip(corners, found):
        words += [(t, (x + x0) / sx, (y + y0) / sy, h / sy) for t, x, y, h in ws]
    kind = lambda t: next((k for k, rx in ROW_WORDS.items() if re.match(rx, t, re.I)), None)
    tagged = [(kind(t), t, x, y, h) for t, x, y, h in words if kind(t)]
    best = None
    for k, t, x, y, h in tagged:
        if k != "respawn":
            continue
        mates = {k2: (x2, y2) for k2, t2, x2, y2, h2 in tagged
                 if k2 != "respawn" and abs(y2 - y) < max(12.0, 1.2 * h) and abs(x2 - x) < 30 * h
                 and ((k2 == "home") == (x2 < x))}
        if mates and (best is None or len(mates) > len(best[1])):
            best = ((x, y, t), mates)
    if best is None:
        # Respawn itself unread: placed between Home and Calibrate by the measured row
        homes = [(x, y) for k, t, x, y, h in tagged if k == "home"]
        cals = [(x, y) for k, t, x, y, h in tagged if k == "calibrate"]
        pair = next(((hm, c) for hm in homes for c in cals if abs(hm[1] - c[1]) < 15 and c[0] > hm[0]), None)
        if not pair or not ROW_CAL:
            return None
        (hx, hy), (cx, cy) = pair
        f = -ROW_CAL["home"] / (ROW_CAL["calibrate"] - ROW_CAL["home"])
        best = ((hx + f * (cx - hx), hy + f * (cy - hy), "placed between Home and Calibrate"), {"home": (hx, hy), "calibrate": (cx, cy)})
        how = best[0][2]
    else:
        how = f"read {best[0][2]!r} beside {sorted(best[1])}"
    (x, y, _), mates = best
    scale = None
    if ROW_CAL:
        k = next((k for k in ("home", "calibrate", "safety") if k in mates), None)
        scale = abs(mates[k][0] - x) / abs(ROW_CAL[k]) if k else None
    return {"x": float(x), "y": float(y), "scale": scale, "how": how, "words": [t for _, t, _, _, _ in tagged],
            "mates": {k: (round(mx - x), round(my - y)) for k, (mx, my) in mates.items()}}


def open_row(call, owner, folder, say, quat_pitched, eye, head, until, tries):
    """The Quick Menu opened and its bottom row found: (row, the Eye the row was seen with). RespawnError otherwise.
    near17b (2026-12-07 05:49/05:51): the Quick Menu opened at a slant 750 px wide and menu_seen called it the MAIN menu
    (main_box starts at 750 px), so each look pressed the menu button again and closed it (nothing -> main menu ->
    nothing -> main menu). Now any menu seen is first read for the row: the row there = the Quick Menu, whatever its
    size; only a menu without it is closed (a real main menu) and the Quick Menu opened by the single press."""
    eye.head_at(0.0)
    seen = []
    row = None
    for attempt in range(4):
        small, native = eye.capture(f"respawn-1-{tries}-{attempt}")
        state = wear.menu_seen(small)
        if state != "nothing":
            row = find_row(small, native, folder)
            if row:
                seen.append(f"{state} with the row")
                break
            if state == "Quick Menu":
                seen.append("Quick Menu, row unread")
                break   # the head looks around below
        seen.append(state)
        call(owner, {"action": "menu", "device": "left", "menu": "quick"})   # opens the QM, or closes a main menu
        time.sleep(1.8)
    else:
        raise RespawnError(f"no Quick Menu seen ({' -> '.join(seen)}); pictures {folder / f'respawn-1-{tries}-*.jpg'}")
    say(f"  respawn: menus seen: {' -> '.join(seen)}")
    # near17 (2026-12-07): the panel box held the upper page only and the row was never read. The row is found by its own
    # words anywhere in the view; when it is not seen, the head looks around (the menu stays: the left hand holds it).
    look_eye = eye
    for dp, dy in ((12, 0), (-12, 0), (0, 15), (0, -15)):
        if row:
            break
        look_eye = wear.Eye(call, owner, folder, say, head, look(quat_pitched, dp, dy), until)
        look_eye.head_at(0.0)
        small, native = look_eye.capture(f"respawn-1-look{dp:+d}{dy:+d}")
        row = find_row(small, native, folder)
    if not row:
        eye.head_at(0.0)
        raise RespawnError(f"no Quick Menu row (Home / Respawn / Calibrate / Safety) read, head looked around too; pictures {folder}")
    return row, look_eye


def respawn(call, owner, folder, say, quat_pitched, left, right, head, until=None):
    """Respawns; returns a one-line proof. RespawnError (with the pictures' folder) when it cannot be shown."""
    folder = folder / time.strftime("respawn-%H%M%S")
    eye = wear.Eye(call, owner, folder, say, head, quat_pitched, until)
    level = wear.Eye(call, owner, folder, say, head, [1.0, 0.0, 0.0, 0.0], until)
    wear.poses(level, left, right)
    before, _ = level.capture("respawn-0-before")
    for tries in (1, 2):
        try:
            row, eye = open_row(call, owner, folder, say, quat_pitched, eye, head, until, tries)
            break
        except RespawnError as error:
            if tries == 2:
                raise
            # near17b asked: a start against a wall could open the menu inside geometry. Once: close what is open (the
            # left menu press closes either menu), step back 0.8 s, and open again.
            say(f"  respawn: {str(error)[:160]}; closing, stepping back, once more")
            small, _ = eye.capture("respawn-1-retry")
            if wear.menu_seen(small) != "nothing":
                call(owner, {"action": "menu", "device": "left", "menu": "quick"})
                time.sleep(1.8)
            wear.poses(level, left, right)
            for hand in ("left", "right"):
                call(owner, {"action": "input", "device": hand, "input": "stick_touch", "value": 1})
            call(owner, {"action": "input", "device": "left", "input": "stick_y", "value": -1.0, "duration_s": 0.8}, timeout=30)
            for hand in ("left", "right"):
                call(owner, {"action": "input", "device": hand, "input": "stick_touch", "value": 0})
            time.sleep(1.0)
            eye.head_at(0.0)
    tx, ty = row["x"], row["y"]
    # The laser's depth from the row's size: 0.52 m pressed Respawn 7 of 7 on the calibrated layout (ROW_CAL); a menu seen
    # smaller is farther. The beam's end is only logged (over the zebra rug it misreads: 12-07, three wrong presses).
    depth = CALIBRATED_DEPTH / row["scale"] if row["scale"] else CALIBRATED_DEPTH
    depth = min(1.2, max(0.35, depth))
    say(f"  respawn: Respawn at ({tx:.0f}, {ty:.0f}), {row['how']}, row scale {row['scale'] and round(row['scale'], 3)}")
    # The press window is narrow (12-07 04:49: 0.52 m read the beam end 12 px below the word and respawned, 0.536 m read
    # 21 px and pressed nothing, twice). A believable reading (within 60 px: not over the rug) more than 15 px off pulls
    # the depth in by 0.01 m, at most 3 times; an unbelievable one is only logged.
    for step in range(4):
        e = eye.point(tx, ty, depth)
        err = None if e is None else ((e[0] - tx) ** 2 + (e[1] - ty) ** 2) ** 0.5
        if err is None or err > 60 or err <= 15 or step == 3:
            break
        depth = round(depth - 0.01, 3)
    say(f"  respawn: pressing at depth {depth:.3f} (beam end read {err if err is None else round(err)} px from the button)")
    call(owner, {"action": "input", "device": "right", "input": "trigger", "value": 1, "duration_s": 0.25})
    time.sleep(2.5)
    small, native = eye.capture("respawn-2-clicked")
    # a confirm dialog, when VRChat shows one
    panel = wear.any_panel(small)
    if panel:
        ls = [(t,) + wear.to_rel(panel, x, y) for t, x, y in wear.ocr_region(native, panel, folder)]
        u, v = wear.to_rel(panel, tx, ty)   # the Respawn button itself is no confirmation
        yes = wear.find(ls, r"^\W*(Yes|Confirm|OK|Respawn)\W*$", where=lambda uu, vv: vv > 0.5 and not (abs(uu - u) < 0.05 and abs(vv - v) < 0.05))
        if yes:
            say(f"  respawn: confirm {yes[0]!r}")
            small, native = eye.click(panel, (yes[1], yes[2]), "respawn-3-confirmed", wait=2.5)
    # close what is still open, by picture
    for attempt in range(3):
        state = wear.menu_seen(small)
        if state == "nothing":
            break
        call(owner, {"action": "menu", "device": "left", "menu": "quick"})
        time.sleep(1.8)
        small, _ = eye.capture(f"respawn-4-close{attempt}")
    else:
        raise RespawnError(f"a menu stays open after the respawn ({state}); pictures {folder}")
    wear.poses(level, left, right)
    after, _ = level.capture("respawn-5-after")
    import cv2
    was_there, bpx, bn = same_place(cv2.imread(str(REFERENCE)), before) if REFERENCE.exists() else (False, None, 0)
    started = "already at spawn" if was_there else f"away from spawn ({_fmt(bpx, bn)})"
    if REFERENCE.exists():
        ok, px, n = same_place(cv2.imread(str(REFERENCE)), after)
        if not ok:
            raise RespawnError(f"the view after the press is not the spawn's ({_fmt(px, n)}; started {started}); pictures "
                               f"{folder}, reference {REFERENCE}")
        return f"at spawn: view matches the spawn reference ({_fmt(px, n)}); started {started}; Respawn {row['how']}"
    ok, px, n = same_place(before, after)
    if ok:
        raise RespawnError(f"no spawn reference yet and the view did not change ({_fmt(px, n)}): walk away first; pictures {folder}")
    REFERENCE.parent.mkdir(parents=True, exist_ok=True)
    cv2.imwrite(str(REFERENCE), after, [cv2.IMWRITE_JPEG_QUALITY, 90])
    return f"respawned (view changed: {_fmt(px, n)}); this view is now the spawn reference {REFERENCE}"


def _fmt(px, n):
    return f"{n} feature matches" if px is None else f"shift {px:.1f} px over {n} matches"
