"""Wearing a Build & Test avatar in the sandbox's VRChat through its main menu and the right laser, verified by VRChat itself.

OSC /avatar/change does NOT wear a local:sdk_ avatar: VRChat's OSCQuery only echoes the value sent (translate-vr-anchor,
2026-12-06 13:49 and 14:14). The truth is VRChat's own log line "Switching <account> to avatar SDK: <name>" plus a parameter
that avatar has in OSCQuery's live tree.

Path (v2, after the 14:52 failure where the hand-anchored Quick Menu opened small and off the recorded aims):
  1. head yaw 10 pitch -35, hands at the start poses; a double tap of the left menu button opens VRChat's MAIN menu, which is
     big and in front of the head. Its panel is found in the left eye (the largest neutral-dark rectangle).
  2. Every target is found by Windows OCR inside that panel (native pixels, upscaled; once more with the head 0.2 m closer,
     mapped back by the panel's outline), else at its place relative to the panel's outline (measured on 13:55's pictures):
     the Avatars tab, "SDK Test Avatars", the tile whose name reads the avatar's (scrolling the list; never clicked unread),
     the selected name checked beside "Apply", Apply (never pressed unread).
  3. Every click: the laser aimed through the target at several depths, the one whose end lands nearest the target kept, then
     corrected closed-loop on the left eye.
Coordinates are a 1584x1728 frame (half of a 3168x3456 render), whatever the session's render size.
"""
import glob
import json
import math
import os
import re
import subprocess
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
W, H = 1584, 1728
# Live 12-06 18:15 on the main menu (head pitch -35): from 15 cm right of the eye at 35 deg the laser crossed the view and
# passed under the bottom tab row (ends 100-150 px low, off the menu); from just below the eye at 45 deg it landed 12 px from
# the Avatars tab at depth 1.0. A Quick Menu (0.8 m, by the left hand) is reached the same way.
FROM, DEG = [0.0, 1.45, -0.05], 45
DEPTHS = (1.0, 0.8, 1.3, 0.6)
import standin_paths  # noqa: E402  per-user paths only through it (12-07); VRChat's folder is shared, read only
VRCHAT_LOGS = standin_paths.vrchat_folder()
CHILD_ENV = None   # the environment of the programs this starts (OCR): preflight sets the stream's stand-in account
# A parameter the avatar has in OSCQuery's live tree that the default "Orbiters" avatar lacks (M2 and M3 both have both; only
# VRChat's log tells M2 from M3).
# Batch 1227 D round 2: "SDK: Plain" is a plain avatar without N4N0 (no capture kit, no marks), for the camera tools' turn without
# N4N0. Built and tested from a C: copy with one float parameter of its own, `Plain/Here`, on the avatar alone (no menu, no
# animator use): the default avatar lacks it, so it proves the avatar worn as the others' parameters do.
UNIQUE = {"SDK: M3 edge marks": "N4N0/Capture/Marks", "SDK: M2 world anchor": "N4N0/World", "SDK: Plain": "Plain/Here"}
# Parameters an avatar must NOT have once worn: a "plain" avatar showing N4N0's is not the turn's avatar (an old build, the wrong
# copy), and the turn would test N4N0's marks, not their absence.
ABSENT = {"SDK: Plain": ("N4N0/Capture/Marks", "N4N0/World", "N4N0/Capture")}
# The December player avatar (Build & Test, profile 1): N4N0's marks and the hand player; M3 and M2 have no N4N0/Player/Open (their
# .vrca read 2026-12-20). Not yet worn by this harness: unproven live.
UNIQUE["SDK: PlayerB1217"] = "N4N0/Player/Open"
UNIQUE["SDK: B1216 player N4N0"] = "N4N0/Player/Open"
# Places on the main menu panel in units of its WIDTH from its top-left corner (its height grows by the tooltip bar under it),
# measured on translate-vr-anchor's 13:55 pictures (auto1..auto3, panel 928 px wide): used only when OCR does not read the
# target, and never for a tile or Apply.
REL = {"avatars_tab": (0.31, 0.59), "sdk": (0.115, 0.515), "list": (0.40, 0.35)}
# Areas of the panel (width units): the tile grid, and Apply's column.
LIST_AREA = (0.17, 0.02, 0.63, 0.60)
APPLY_X = (0.60, 0.82)
# Apply under the selected name (width units), measured on the 12-20 07:03 and 12-21 03:28 pictures (panel 945 px wide): name line
# at y 1034, Apply at 1063, both centred at x 1290.
APPLY_U, APPLY_BELOW_NAME = 0.712, 0.031


def placed_apply(lines, where, names_it):
    """(Apply placed under the selected name, the name line) when the name of this avatar is read in Apply's column, else
    (None, None). Live, every wear that worked read the name at v 0.42-0.44 and "Apply" at (0.71, 0.47)."""
    named = [x for x in lines if where(x[1], x[2]) and names_it(x[0])]
    if not named:
        return None, None
    n = min(named, key=lambda x: x[2])
    return ("Apply (placed under the name)", APPLY_U, n[2] + APPLY_BELOW_NAME), n


class WearError(Exception):
    pass


class MenuNotOpen(WearError):
    """No VRChat menu seen open within the budget: fail fast (no retry)."""


# ---- VRChat's own record (read only) -----------------------------------------------------------------------------

def switches(create_time):
    """[(time text, avatar name)] of VRChat's log for the VRChat started at create_time."""
    paths = [p for p in glob.glob(str(VRCHAT_LOGS / "output_log_*.txt")) if os.path.getctime(p) >= create_time - 60]
    if not paths:
        return []
    out = []
    with open(max(paths, key=os.path.getctime), encoding="utf-8", errors="replace") as f:
        for line in f:
            m = re.match(r"^(\S+ \S+) .*\[Behaviour\] Switching \S+ to avatar (.+?)\s*$", line)
            if m:
                out.append((m.group(1), m.group(2)))
    return out


def param_present(oscquery, pid, path):
    node, _ = oscquery(pid, "/avatar/parameters/" + path)
    return node is not None and ("TYPE" in node or "CONTENTS" in node)


def worn(oscquery, pid, create_time, name, param_wait_s=10.0):
    """(ok, detail): VRChat's last switch is `name` and, for a known avatar, its parameter is live (waited for up to
    `param_wait_s`: OSCQuery's tree fills a moment after the switch)."""
    s = switches(create_time)
    last = s[-1][1] if s else None
    if last != name:
        return False, f"VRChat's log: last switch {s[-1] if s else 'none since launch'}"
    p = UNIQUE.get(name)
    end = time.monotonic() + param_wait_s
    while p and not param_present(oscquery, pid, p):
        if time.monotonic() > end:
            return False, f"VRChat's log says {name} (at {s[-1][0]}) but OSCQuery has no {p} after {param_wait_s:.0f} s"
        time.sleep(1.0)
    there = [a for a in ABSENT.get(name, ()) if param_present(oscquery, pid, a)]
    if there:
        return False, f"VRChat's log says {name} (at {s[-1][0]}) but OSCQuery has {', '.join(there)}: not the plain avatar"
    return True, f"VRChat's log: switched to {name} at {s[-1][0]}" + (f"; OSCQuery has {p}" if p else "")


# ---- pictures, panel, OCR, laser ------------------------------------------------------------------------------------

def panel_box(small, min_w=600, max_w=1584, fill=0.55, close=9):
    """A VRChat menu panel: the largest neutral-dark, mostly filled rectangle (x0, y0, x1, y1) of the 1584 frame, or None."""
    import cv2
    import numpy as np
    f = small.astype(int)
    mx, mn = f.max(2), f.min(2)
    mask = ((mx - mn) < 16) & (mx < 55) & (mx > 8)
    m = cv2.morphologyEx(mask.astype(np.uint8), cv2.MORPH_CLOSE, np.ones((close, close), np.uint8))
    n, _, stats, _ = cv2.connectedComponentsWithStats(m)
    best = None
    for i in range(1, n):
        x, y, w, h, a = stats[i]
        if not (min_w <= w <= max_w) or h < 0.4 * w or h > 1.3 * w or a / (w * h) < fill:
            continue
        if best is None or a > best[4]:
            best = (x, y, w, h, a)
    if not best:
        return None
    x, y, w, h, _ = best
    return (int(x), int(y), int(x + w), int(y + h))


def to_px(box, rel):
    """Panel units (fractions of its width from its top-left corner) to 1584-frame pixels."""
    w = box[2] - box[0]
    return box[0] + rel[0] * w, box[1] + rel[1] * w


def to_rel(box, x, y):
    w = box[2] - box[0]
    return (x - box[0]) / w, (y - box[1]) / w


def ocr_image(img, folder, up):
    """Windows OCR (ocr.ps1): [(text, x, y)] with line centres in `img`'s pixels."""
    import cv2
    big = cv2.resize(img, None, fx=up, fy=up, interpolation=cv2.INTER_CUBIC)
    path = folder / "_ocr.png"
    cv2.imwrite(str(path), big)
    try:
        r = subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command",
                            f"[Console]::OutputEncoding=[Text.Encoding]::UTF8; & '{HERE / 'ocr.ps1'}' '{path}'"],
                           capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=60, env=CHILD_ENV)
    finally:
        path.unlink(missing_ok=True)
    out = []
    for line in r.stdout.splitlines():
        try:
            d = json.loads(line)
        except ValueError:
            continue
        ws = d.get("words") or []
        if ws:
            xs = [w["x"] for w in ws] + [w["x"] + w["w"] for w in ws]
            ys = [w["y"] for w in ws] + [w["y"] + w["h"] for w in ws]
            out.append((d["text"], (min(xs) + max(xs)) / 2 / up, (min(ys) + max(ys)) / 2 / up))
    return out


def ocr_region(native, box, folder, up=3):
    """OCR of a 1584-frame box at the capture's native resolution: [(text, x, y)] in 1584-frame pixels."""
    sx, sy = native.shape[1] / W, native.shape[0] / H
    x0, y0 = max(0, int(box[0] * sx)), max(0, int(box[1] * sy))
    x1, y1 = min(native.shape[1], int(box[2] * sx)), min(native.shape[0], int(box[3] * sy))
    up = min(up, 9000 / max(1, x1 - x0, y1 - y0))
    return [(t, (x + x0) / sx, (y + y0) / sy) for t, x, y in ocr_image(native[y0:y1, x0:x1], folder, up)]


def homography(near_small, far_small, far_box):
    """Near-view pixels -> far-view pixels (ORB features on the panel, RANSAC), or None."""
    import cv2
    import numpy as np
    g1, g2 = cv2.cvtColor(near_small, cv2.COLOR_BGR2GRAY), cv2.cvtColor(far_small, cv2.COLOR_BGR2GRAY)
    mask2 = np.zeros_like(g2)
    mask2[far_box[1]:far_box[3], far_box[0]:far_box[2]] = 255
    orb = cv2.ORB_create(4000)
    k1, d1 = orb.detectAndCompute(g1, None)
    k2, d2 = orb.detectAndCompute(g2, mask2)
    if d1 is None or d2 is None:
        return None
    matches = cv2.BFMatcher(cv2.NORM_HAMMING, crossCheck=True).match(d1, d2)
    if len(matches) < 30:
        return None
    a = np.float32([k1[m.queryIdx].pt for m in matches]).reshape(-1, 1, 2)
    b = np.float32([k2[m.trainIdx].pt for m in matches]).reshape(-1, 1, 2)
    Hm, inl = cv2.findHomography(a, b, cv2.RANSAC, 4.0)
    if Hm is None or int(inl.sum()) < 25:
        return None
    return Hm


def find(lines, pattern, where=None):
    rx = re.compile(pattern, re.I)
    for t, x, y in lines:
        if rx.search(t) and (where is None or where(x, y)):
            return t, x, y
    return None


def laser_end(small):
    """The right laser's far end on the left eye: the teal component reaching nearest the bottom-right corner (the right hand;
    the left hand's laser is drawn too, on the left), its point farthest from that corner."""
    import cv2
    import numpy as np
    b, g, r = small[..., 0].astype(int), small[..., 1].astype(int), small[..., 2].astype(int)
    mask = (r < 40) & (g > 190) & (b > 130) & (b < 200)
    ys, xs = np.nonzero(mask)
    if len(xs) < 20:
        return None
    _, labels = cv2.connectedComponents(cv2.dilate(mask.astype(np.uint8), np.ones((5, 5), np.uint8)))
    near = int(np.argmin((xs - W) ** 2 + (ys - H) ** 2))
    keep = labels[ys, xs] == labels[ys[near], xs[near]]
    sx, sy = xs[keep], ys[keep]
    # The beam's colour changes along it (brighter mid-way), so its pixels fall in several components (live 18:28: the
    # component by the hand ended 400 px short of the dot). Along the line fitted on the hand's piece, every beam-coloured
    # pixel within 10 px of the line counts, walked outward until a gap of 60 px.
    loose = (r < 110) & (g > 150) & (b > 110) & (g - r > 90)
    lys, lxs = np.nonzero(loose)
    if len(sx) >= 20 and len(lxs):
        vx, vy, x0, y0 = cv2.fitLine(np.stack([sx, sy], 1).astype(np.float32), cv2.DIST_L2, 0, 0.01, 0.01).ravel()
        if vx * (W - x0) + vy * (H - y0) > 0:   # point away from the hand's corner
            vx, vy = -vx, -vy
        along = (lxs - x0) * vx + (lys - y0) * vy
        off = np.abs((lxs - x0) * vy - (lys - y0) * vx)
        on = off < 10
        if on.any():
            order = np.argsort(along[on])
            a, px, py = along[on][order], lxs[on][order], lys[on][order]
            start = int(np.searchsorted(a, ((sx - x0) * vx + (sy - y0) * vy).min()))
            end = start
            for i in range(start + 1, len(a)):
                if a[i] - a[end] > 60:
                    break
                end = i
            if end > start:
                return float(px[end]), float(py[end])
    k = int(np.argmax((sx - W) ** 2 + (sy - H) ** 2))
    return float(sx[k]), float(sy[k])


class Eye:
    def __init__(self, call, owner, folder, say, head, quat_head, until=None):
        self.call, self.owner, self.folder, self.say = call, owner, folder, say
        self.head, self.quat = head, quat_head
        self.until = until   # time.monotonic() past which every capture refuses (the preflight's budget)
        self.depth = None
        self.aims = 0
        self.offsets = []   # (laser end - aimed pixel) of plausible aims, for the bias
        folder.mkdir(parents=True, exist_ok=True)

    def capture(self, name, keep=True):
        """(small 1584x1728, native left eye) as cv2 images; a JPEG kept when `keep`, the PNGs deleted."""
        import cv2
        if self.until and time.monotonic() > self.until:
            raise WearError(f"out of time (the preflight's budget) before the picture '{name}'")
        prefix = self.folder / name
        for attempt in (1, 2):   # a capture can time out on a loaded computer
            try:
                self.call(self.owner, {"action": "capture", "output_prefix": str(prefix)}, timeout=45)
                break
            except Exception as error:
                if attempt == 2:
                    raise WearError(f"capture failed twice: {str(error)[:120]}")
        try:
            im = cv2.imread(f"{prefix}-left.png")
            if im is None:
                raise WearError("capture unreadable")
            small = cv2.resize(im, (W, H), interpolation=cv2.INTER_AREA)
            if keep:
                cv2.imwrite(str(self.folder / f"{name}.jpg"), small, [cv2.IMWRITE_JPEG_QUALITY, 85])
            return small, im
        finally:
            for eye in ("left", "right"):
                Path(f"{prefix}-{eye}.png").unlink(missing_ok=True)

    def head_at(self, metres=0.0):
        """The head at its pose, moved `metres` along its view."""
        w, x, y, z = self.quat
        f = (-(2 * (x * z + w * y)), -(2 * (y * z - w * x)), -(1 - 2 * (x * x + y * y)))
        pos = [self.head[i] + f[i] * metres for i in range(3)]
        self.call(self.owner, {"action": "pose", "device": "head", "position": pos, "rotation": self.quat, "duration_s": 0.2})
        time.sleep(0.6)

    def read(self, small, native, box, name, need):
        """OCR lines of the panel [(text, u, v)] in panel units. When `need(lines)` is not met, once more with the head 0.22 m
        closer (bigger text), mapped back onto this view by feature matching, merged."""
        lines = [(t,) + to_rel(box, x, y) for t, x, y in ocr_region(native, box, self.folder)]
        if need(lines):
            return lines
        self.head_at(0.22)
        try:
            near_small, near_native = self.capture(name + "-near")
        finally:
            self.head_at(0.0)
        Hm = homography(near_small, small, box)
        if Hm is None:
            self.say(f"  {name}: near view not matched to the far one")
            return lines
        import numpy as np
        corners = np.float32([[box[0], box[1]], [box[2], box[1]], [box[2], box[3]], [box[0], box[3]]]).reshape(-1, 1, 2)
        inv = np.linalg.inv(Hm)
        nb = cv2_perspective(corners, inv)
        near_box = (max(0, nb[:, 0].min()), max(0, nb[:, 1].min()), min(W, nb[:, 0].max()), min(H, nb[:, 1].max()))
        near = ocr_region(near_native, near_box, self.folder, up=2)
        if near:
            pts = cv2_perspective(np.float32([[x, y] for _, x, y in near]).reshape(-1, 1, 2), Hm)
            lines = lines + [(t,) + to_rel(box, float(p[0]), float(p[1])) for (t, _, _), p in zip(near, pts)]
        return lines

    # -- the laser --
    def point(self, x, y, depth):
        self.call(self.owner, {"action": "point", "device": "right", "pixel": [x, y], "size": [W, H], "from": FROM, "laser_deg": DEG, "depth": depth})
        time.sleep(0.6)
        small, _ = self.capture("_aim", keep=False)
        e = laser_end(small)
        self.aims += 1
        self.say(f"    aim {self.aims}: pixel ({x:.0f}, {y:.0f}) depth {depth} -> laser end {e}")
        try:   # the last aim's picture stays (small JPEG) for the diagnosis of a failed wear
            import cv2
            cv2.imwrite(str(self.folder / "_aim-last.jpg"), cv2.resize(small, (W // 2, H // 2)), [cv2.IMWRITE_JPEG_QUALITY, 75])
        except Exception:
            pass
        return e

    def aim(self, tx, ty, box, tol=10, learn=True):
        """OPEN LOOP since 12-06 19:05: the laser is pointed at (tx, ty) and left there; the detected end is only logged.
        Live: from just below the eye at 45 deg the dot sat on the target (18:28 picture), while the detected beam tip
        reads ~40 px high on rows and tabs (the beam runs on past the dot); every 'correction' moved the click off its
        target (18:52, 19:00: the tab's bottom edge, then the VRC+ tab instead of the M3 tile). The next page's OCR checks
        each click instead (the wear reads every page before acting)."""
        self.point(tx, ty, self.depth or DEPTHS[0])
        self.depth = self.depth or DEPTHS[0]

    def aim_closed_loop(self, tx, ty, box, tol=10, learn=True):
        """The closed loop (kept for diagnosis; not used): the end must land on the panel."""
        def inside(e):
            # generous: at depth 0.72 the end lands 30-80 px below the aim (memory sandbox-menu-laser), and a target on
            # the panel's bottom row (the Avatars tab) then ends below the panel until the loop corrects it
            return e is not None and box[0] - 150 <= e[0] <= box[2] + 150 and box[1] - 150 <= e[1] <= box[3] + 150
        # Since 12-06 18:15 (FROM just below the eye, 45 deg) the open-loop aim lands within ~40 px, so the loop only trims a
        # bias (laser end minus aimed pixel, the median of the plausible ones, kept across clicks). A detected end more than
        # OUTLIER px from where it should be is a misdetection (live 18:20: a teal highlight on the avatar list read as the
        # end, 330 px off; the old loop chased it off the menu) and is ignored, never corrected from.
        # live 18:52: a bias learnt on the tab row (its beam tip reads ~38 px high) moved every later aim, widened this gate,
        # and a fixed teal blob (669, 1046) passed for the end: the gate is fixed, around the target, and an end that stays
        # put while the aim moves is not the laser's.
        OUTLIER = 90
        d = self.depth or DEPTHS[0]
        self.depth = d
        closest = None
        last = None
        for _ in range(4):
            bx, by = self.bias()
            x, y = min(W - 4, max(4, tx - bx)), min(H - 4, max(4, ty - by))
            e = self.point(x, y, d)
            stuck = e is not None and last is not None and math.hypot(e[0] - last[2][0], e[1] - last[2][1]) < 3                 and math.hypot(x - last[0], y - last[1]) > 15
            if e is not None:
                last = (x, y, e)
            if e is None or not inside(e) or stuck or math.hypot(e[0] - tx, e[1] - ty) > OUTLIER:
                self.say(f"      end {e} ignored (not where the aim puts it)")
                continue
            if learn:
                self.offsets.append((e[0] - x, e[1] - y))
            err = math.hypot(tx - e[0], ty - e[1])
            if closest is None or err < closest[0]:
                closest = (err, x, y)
            if abs(tx - e[0]) <= tol and abs(ty - e[1]) <= tol:
                return
        if closest and closest[0] <= 2 * tol + 10:   # the end jitters ~20 px (live 15:50): the closest aim is good enough
            self.call(self.owner, {"action": "point", "device": "right", "pixel": [closest[1], closest[2]], "size": [W, H], "from": FROM, "laser_deg": DEG, "depth": d})
            time.sleep(0.5)
            return
        if closest is None and len(self.offsets) >= 2:   # no end seen this time: the open-loop aim with the known bias
            bx, by = self.bias()
            self.say(f"      no laser end seen near ({tx:.0f}, {ty:.0f}): open-loop aim with the bias ({bx:.0f}, {by:.0f})")
            self.call(self.owner, {"action": "point", "device": "right", "pixel": [tx - bx, ty - by], "size": [W, H], "from": FROM, "laser_deg": DEG, "depth": d})
            time.sleep(0.5)
            return
        raise WearError(f"the laser did not settle on ({tx:.0f}, {ty:.0f}) (closest {closest and round(closest[0])} px)")

    def bias(self):
        if not self.offsets:
            return 0.0, 0.0
        xs, ys = sorted(o[0] for o in self.offsets[-6:]), sorted(o[1] for o in self.offsets[-6:])
        return xs[len(xs) // 2], ys[len(ys) // 2]

    def click(self, box, rel, name, wait=2.5, tol=12, learn=True):
        tx, ty = to_px(box, rel)
        self.aim(tx, ty, box, tol, learn)
        self.call(self.owner, {"action": "input", "device": "right", "input": "trigger", "value": 1, "duration_s": 0.25})
        time.sleep(wait)
        return self.capture(name)


def cv2_perspective(pts, Hm):
    import cv2
    return cv2.perspectiveTransform(pts, Hm).reshape(-1, 2)

# ---- the path -------------------------------------------------------------------------------------------------------

def rebox(small, box):
    """The panel found again after a click; kept as before when it is missing or its width changed (a partial detection)."""
    nb = panel_box(small)
    if nb and abs((nb[2] - nb[0]) - (box[2] - box[0])) <= 0.08 * (box[2] - box[0]):
        return nb
    return box


def poses(eye, left, right):
    eye.head_at(0.0)
    eye.call(eye.owner, {"action": "pose", "device": "left", "position": left, "rotation": [1, 0, 0, 0], "duration_s": 0.3})
    eye.call(eye.owner, {"action": "pose", "device": "right", "position": right, "rotation": [1, 0, 0, 0], "duration_s": 0.3})
    time.sleep(0.4)


def clear(b):
    """A panel, not the world: clear of the top, and not spanning the frame from side to side (a dark sky, wall or floor
    does). A menu may run off the right or bottom edge (live 12-06 16:37: the main menu cut by the right edge)."""
    return bool(b) and b[1] > 3 and not (b[0] <= 3 and b[2] >= W - 3)


def main_box(small):
    """The main menu's panel (928 px wide on 12-06 13:55), when seen whole (not touching the frame's edges, as a dark sky or
    floor would)."""
    b = panel_box(small, min_w=750, fill=0.42, close=15)
    return b if clear(b) else None


def quick_box(small):
    """The Quick Menu's panel (Launch Pad + Explore column, ~550-580 px wide about 0.8 m from the head on 12-06): seen at a
    slant, so it fills only ~0.5 of its box (regression set: regress/)."""
    b = panel_box(small, min_w=250, max_w=749, fill=0.42, close=15)
    return b if clear(b) else None


def menu_seen(small):
    """'main menu', 'Quick Menu' or 'nothing', from the picture alone."""
    return "main menu" if main_box(small) else ("Quick Menu" if quick_box(small) else "nothing")


def qm_avatars(lines):
    """The Quick Menu's Avatars tile in its panel units: its label read by OCR (row 1, column 3 of the Launch Pad grid; a
    banner's "Avatar" does not count), else placed from "Groups" (row 2, column 2), which OCR read on all of 12-06's
    pictures while the laser often crosses "Avatars" (measured on regress/02: Avatars - Groups = (+0.17, -0.09))."""
    av = find(lines, r"^\W*Avatars\W*$", where=lambda u, v: 0.45 < u < 0.70 and 0.22 < v < 0.38)
    if av:
        return f"read {av[0]!r}", av[1], av[2]
    g = find(lines, r"Groups", where=lambda u, v: 0.28 < u < 0.52 and 0.32 < v < 0.47)
    if g:
        return f"placed from 'Groups' at ({g[1]:.2f}, {g[2]:.2f})", g[1] + 0.17, g[2] - 0.09
    return None


def menu_log_open(create_time):
    """VRChat's main menu open per its own log (the last "Immobile status changed to: True|False"), None before any line.
    The sandbox's close_menus reads the same line (vrchat_life.menu_open)."""
    paths = [p for p in glob.glob(str(VRCHAT_LOGS / "output_log_*.txt")) if os.path.getctime(p) >= create_time - 60]
    if not paths:
        return None
    with open(max(paths, key=os.path.getctime), encoding="utf-8", errors="replace") as f:
        found = re.findall(r"Immobile status changed to: (True|False)", f.read())
    return None if not found else found[-1] == "True"


def any_panel(small):
    """The largest VRChat menu panel seen whole, whatever its size (the main menu stands farther in some places)."""
    b = panel_box(small, min_w=250, fill=0.42, close=15)
    return b if clear(b) else None


TILE_TOP = 0.125   # above it, in panel units, a click lands on the page's title
RIGHT_AWAY = ([0.3, 0.9, -0.05], [math.cos(math.radians(-40)), math.sin(math.radians(-40)), 0.0, 0.0])
LEFT_AWAY = ([-0.3, 0.9, -0.05], [math.cos(math.radians(-40)), math.sin(math.radians(-40)), 0.0, 0.0])


def double_tap(eye, attempt):
    """VRChat's main menu: the sandbox's atomic `menu: double` (press, release, gap, press on the controller's own clock,
    sandbox.py 36580ad8). A controller started before it refuses the value; then two `quick` calls, the second 0.1 s after
    the first returns (that controller's calls waited 3.5-15 s for its process scan; 0.1 opened the main menu on 12-06
    16:32 and 16:38, 0.0 and 0.25 did not). Returns a tag for the picture."""
    # live 12-06 after the reboot: 150 and 220 ms never opened it after `pre`'s neutral (5 runs), 90 ms twice of five
    gap_ms = (60, 90, 40, 120, 75, 90)[min(attempt, 5)]
    try:
        eye.call(eye.owner, {"action": "menu", "device": "left", "menu": "double", "gap_ms": gap_ms})
        return f"double{gap_ms}ms"
    except Exception as error:
        if "menu must be" not in str(error):
            raise
    gap = (0.1, 0.2, 0.05)[min(attempt, 2)]
    eye.call(eye.owner, {"action": "menu", "device": "left", "menu": "quick"})
    time.sleep(gap)
    eye.call(eye.owner, {"action": "menu", "device": "left", "menu": "quick"})
    return f"double-calls{gap}"


def open_main_menu(eye, left, right, create_time=None, budget_s=45):
    """VRChat's main menu, open in front of the head: (small, native, panel box). The route that wore M2/M3 on 12-06 11:01,
    11:41 and 12:06: Quick Menu closed, a double tap of the left menu button, the main menu. Never assumes a menu's state:
    a picture (and VRChat's log for the main menu) before any press and after each one decides. A Quick Menu seen is closed
    by one press first (a double tap would only toggle it). Then the left hand goes down and aside (its laser otherwise
    competes with the right one, marks agent 12:00). Nothing open within `budget_s`, counted to the end of every step:
    MenuNotOpen with the pictures."""
    t0 = time.monotonic()
    poses(eye, left, right)
    seen = []

    def look(tag):
        small, native = eye.capture(f"wear-1-{len(seen)}-{tag}")
        log = menu_log_open(create_time) if create_time else None
        panel = any_panel(small)
        state = ("main menu" if (log or (log is None and main_box(small))) and panel else
                 "Quick Menu" if panel else "nothing")
        seen.append(f"{tag}: {state}" + (f" (log {'open' if log else 'closed'})" if log is not None else ""))
        return state, small, native, panel

    doubles = [0]
    state, small, native, panel = look("look")
    while True:
        if state == "main menu":
            eye.say(f"  main menu seen open ({'; '.join(seen)}; {time.monotonic() - t0:.0f} s): panel {panel}")
            eye.call(eye.owner, {"action": "pose", "device": "left", "position": LEFT_AWAY[0], "rotation": LEFT_AWAY[1], "duration_s": 0.3})
            time.sleep(0.5)
            return small, native, panel
        if time.monotonic() - t0 > budget_s:
            break
        if state == "Quick Menu":     # close it first: one press, proven by the next picture
            eye.call(eye.owner, {"action": "menu", "device": "left", "menu": "quick"})
            time.sleep(1.5)
            state, small, native, panel = look("closeqm")
        else:                         # nothing open: the double tap
            tag = double_tap(eye, doubles[0])
            doubles[0] += 1
            time.sleep(2.0)
            state, small, native, panel = look(tag)
    raise MenuNotOpen(f"no VRChat main menu seen open in {time.monotonic() - t0:.0f} s ({'; '.join(seen)}); pictures "
                      f"{eye.folder / 'wear-1-*.jpg'}")


def tile_pattern(name):
    short = name[len("SDK: "):] if name.startswith("SDK: ") else name
    words = [w for w in re.split(r"\s+", short) if len(w) >= 2]
    alts = [r"\b" + re.escape(words[0]) + r"\b" + (r".*" + re.escape(words[1][:4]) if len(words) > 1 else "")]
    if len(words) > 2:
        alts.append(re.escape(words[1]) + r"\s*" + re.escape(words[2][:3]))
    return short, "|".join(f"(?:{x})" for x in alts)


def wear(call, owner, folder, name, say, quat_head, left, right, head, scrolls=4, until=None, create_time=None,
         blind=0, sdk_lower=0.0, tile=None, top=0):
    """Puts the avatar `name` ("SDK: <x>") on through the main menu. Raises WearError with what was seen. The caller closes menus
    (a neutral pass) and verifies with worn(). Known from an earlier turn, each saves a reading (10-20 s): `blind` scrolls down
    once the list was read and does not show the avatar (after `top` scrolls up: VRChat reopens the list where it was left, 2026-12-22 11:04), `sdk_lower` how far under SDK Test Avatars' read name its row takes the click, `tile` what the
    tile's name reads, where two avatars' names are alike."""
    eye = Eye(call, owner, folder, say, head, quat_head, until)
    short, tile_rx = tile_pattern(name)
    tile_rx = tile or tile_rx
    sdk_where = lambda u, v: u < 0.3 and 0.25 < v < 0.62   # noqa: E731 (the left column of the Avatars page)
    has_sdk = lambda ls: find(ls, r"SDK\s*Te", where=sdk_where) is not None   # noqa: E731

    small, native, box = open_main_menu(eye, left, right, create_time)
    lines = eye.read(small, native, box, "wear-1", has_sdk)
    sdk = find(lines, r"SDK\s*Te", where=sdk_where)
    if not sdk:
        tab = find(lines, r"\bAvatars\b", where=lambda u, v: v > 0.5 and 0.2 < u < 0.45)
        rel = (tab[1], tab[2]) if tab else REL["avatars_tab"]
        say(f"  Avatars tab: {'read ' + repr(tab[0]) if tab else 'not read: its place on the panel'} ({rel[0]:.2f}, {rel[1]:.2f})")
        small, native = eye.click(box, rel, "wear-2-avatars", 3.0, tol=45, learn=False)   # a 70 px tab; its beam tip reads ~38 px high
        box = rebox(small, box)
        lines = eye.read(small, native, box, "wear-2", has_sdk)
        sdk = find(lines, r"SDK\s*Te", where=sdk_where)
    rel = (sdk[1], sdk[2] + sdk_lower) if sdk else REL["sdk"]
    say(f"  SDK Test Avatars: {'read ' + repr(sdk[0]) if sdk else 'not read: its place on the panel'} ({rel[0]:.2f}, {rel[1]:.2f})")
    small, native = eye.click(box, rel, "wear-3-sdk", 3.0, tol=18)
    box = rebox(small, box)
    # 2026-12-07 13:42Z (fresh launch, the menu farther than 1 m): the click landed one row high, on the empty "Favorite
    # Avatars", and the wear scrolled an empty list to the end. The page's title says which row opened; a neighbour of
    # "SDK Test Avatars" is corrected by the gap between that row and SDK's in the left column (at most twice).
    for fix in range(2):
        page = eye.read(small, native, box, f"wear-3-page{fix}", lambda ls: True)
        # 19:56 (after the crash): the title read "Recent", VRChat's default page: the click had not registered at all.
        title = find(page, r"SDK\s*Te|Favorite|Owned|Recent", where=lambda u, v: u > 0.17 and v < 0.12)
        if not title or re.search(r"SDK\s*Te", title[0], re.I):
            break
        word = re.search(r"Favorite|Owned|Recent", title[0], re.I).group(0)
        sdk_now = find(page, r"SDK\s*Te", where=sdk_where)
        landed = find(page, word, where=sdk_where)
        if not sdk_now:
            break
        if word.lower() == "favorite" and landed:   # the row just above SDK: the click landed high, aim as far below
            rel = (sdk_now[1], sdk_now[2] + (sdk_now[2] - landed[2]))
            say(f"  opened '{title[0]}' instead of SDK Test Avatars: aiming {sdk_now[2] - landed[2]:+.3f} lower ({rel[0]:.2f}, {rel[1]:.2f})")
        else:   # the default page or a far row: the click did not take, click SDK's row again where it reads now
            rel = (sdk_now[1], sdk_now[2])
            say(f"  opened '{title[0]}' instead of SDK Test Avatars: clicking its row again ({rel[0]:.2f}, {rel[1]:.2f})")
        small, native = eye.click(box, rel, f"wear-3-sdk-fix{fix}", 3.0, tol=18)
        box = rebox(small, box)

    in_list = lambda u, v: LIST_AREA[0] < u < LIST_AREA[2] and LIST_AREA[1] < v < LIST_AREA[3]   # noqa: E731
    has_tile = lambda ls: find(ls, tile_rx, where=in_list) is not None   # noqa: E731
    order = ["down"] * scrolls + ["up"] * (2 * scrolls)
    hit = None
    for step in range(len(order) + 1):
        # 2026-12-22 (a launch nearly lost): the laser left on the list by the scroll lay over the middle tile's name, OCR missed it,
        # and the wear scrolled past the avatar it looked for, four times. The right hand goes down and aside before each reading.
        eye.call(owner, {"action": "pose", "device": "right", "position": RIGHT_AWAY[0], "rotation": RIGHT_AWAY[1], "duration_s": 0.2})
        time.sleep(0.5)
        small, native = eye.capture(f"wear-4-list{step}")
        box = rebox(small, box)
        lines = eye.read(small, native, box, f"wear-4-list{step}", has_tile)
        hit = find(lines, tile_rx, where=in_list)
        if hit or step == len(order):
            break
        seen = [t for t, u, v in lines if in_list(u, v) and re.search(r"SDK|:", t)][:4]
        if step == 0 and (blind or top):
            say(f"  list: '{short}' not read where the list was left (read {seen}); {top} scrolls up, {blind} down")
            eye.aim(*to_px(box, REL["list"]), box)
            for way in [1] * top + [-1] * blind:
                eye.call(owner, {"action": "input", "device": "right", "input": "stick_y", "value": way, "duration_s": 0.45})
                time.sleep(1.3 if way < 0 else 0.6)
            continue
        say(f"  list: '{short}' not read (step {step}; read {seen}); scroll {order[step]}")
        eye.aim(*to_px(box, REL["list"]), box)
        eye.call(owner, {"action": "input", "device": "right", "input": "stick_y", "value": -1 if order[step] == "down" else 1, "duration_s": 0.45})
        time.sleep(1.3)
    if not hit:
        raise WearError(f"'{short}' never read in SDK Test Avatars (pictures {folder}\\wear-4-list*.jpg)")
    say(f"  tile: read {hit[0]!r} at ({hit[1]:.2f}, {hit[2]:.2f})")
    # A tile read at the list's very top edge (0.10) was clicked on the page's title, which took the list back to its top.
    small, native = eye.click(box, (hit[1], max(hit[2], TILE_TOP)), "wear-5-tile", 3.0, tol=30)
    box = rebox(small, box)
    apply_where = lambda u, v: APPLY_X[0] < u < APPLY_X[1] and 0.2 < v < 0.62   # noqa: E731

    # The name above Apply wraps and OCR reads parts of it (live 19:09: ['arks', 'Ap ly'] for "SDK: M3 edge marks"): a
    # fragment of 4+ letters of one of the name's own words counts. A wrong pick is still caught after Apply: VRChat's log
    # must name exactly this avatar (worn()).
    words = [w for w in re.findall(r"[a-z0-9]+", short.lower()) if len(w) >= 4]

    def names_it(t):
        if re.search(tile_rx, t, re.I):
            return True
        frag = re.sub(r"[^a-z0-9]", "", t.lower())   # live 19:15: 'ma ks', 'rks' for "marks"
        if len(frag) >= 3 and any(is_subsequence(frag, w) for w in words):
            return True
        # live 2026-12-14 02:58: '1214 player' for "B1214 player N4N0": each word read on its own (4+ letters) counts too.
        return any(len(p) >= 4 and any(is_subsequence(p, w) for w in words) for p in re.findall(r"[a-z0-9]+", t.lower()))

    def is_subsequence(f, w):
        it = iter(w)
        return all(c in it for c in f)

    def chosen_of(ls):
        a = find(ls, r"^Apply$|\bApply\b|^Ap\s?p?l\s?y$", where=apply_where)
        if not a:
            return a, None
        near = [x for x in ls if abs(x[1] - a[1]) < 0.12 and 0 < a[2] - x[2] < 0.12]
        return a, next((x for x in near if names_it(x[0])), None)

    lines = eye.read(small, native, box, "wear-5", lambda ls: all(chosen_of(ls)))
    apply_hit, chosen = chosen_of(lines)
    if not apply_hit:
        # 2026-12-21 03:28 (launch 1): the name above Apply read ('arks' at 0.76, 0.44), "Apply" itself not, on two tries; the pane
        # is the same on the 12-20 07:03 picture that wore M3: Apply's line sits APPLY_BELOW_NAME under the name, centred at
        # APPLY_U. Placed only under a name of this avatar read in Apply's column; VRChat's log still has to name it (worn()).
        apply_hit, chosen = placed_apply(lines, apply_where, names_it)
    if not apply_hit:
        raise WearError(f"after the tile click 'Apply' is not read (picture {folder}\\wear-5-tile.jpg); not pressing blind")
    if not chosen:
        others = [t for t, u, v in lines if abs(u - apply_hit[1]) < 0.12 and 0 < apply_hit[2] - v < 0.09]
        raise WearError(f"the selected avatar does not read '{short}' (above Apply: {others[:3]}); not applying")
    say(f"  selected {chosen[0]!r}; Apply at ({apply_hit[1]:.2f}, {apply_hit[2]:.2f})")
    # live 19:18: a click on the OCR'd word "Apply" did nothing (twice, also held 0.8 s); 30 px below it the switch came
    eye.click(box, (apply_hit[1], apply_hit[2] + 30 / (box[2] - box[0])), "wear-6-apply", 6.0, tol=18)
