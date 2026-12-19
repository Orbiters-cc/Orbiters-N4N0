"""board_view (2026-12-07): the avatar at the translation board's spot and view, the same before every build's run, with no
OCR in the loop. The translation stream lost five turns (near12-near16) getting the board in view: OCR centring was shaky
and the "redrop" (back away, walk forward) never came back to the same spot (near16: nose against the board).

Steps, in your held turn (never a launch, a cold start or a VRChat close):
  1. respawn by the Quick Menu (respawn.py: proven by the view against the spawn reference);
  2. the fixed route from the spawn (near6.sh's, which ended at the same spot in near14 and near16): sticks touched, head
     level, left stick forward 3.5 s, right stick 0.9 for 0.35 s, forward 1.2 s, right stick -0.9 for 0.35 s;
     The turns are not repeatable (a 0.05 s pulse turns ~4.5 deg): the body is turned back by picture after the first
     turn (against state/board-mid.jpg) and at the end (against the reference), only beyond 3 deg;
  3. ONE yaw-0 picture judged against the reference (state/board-view.jpg: a board_view run, the median one; the old
     near16 picture is state/board-view-near16.jpg) by THE GATE (orchestrator 2026-12-07, "a fair, comparable look"):
     the words box whole inside the middle 70 % of both eyes at the reading yaw, board scale 0.8-1.15, board yaw +-5 deg;
  4. the head at --yaw (default READ_YAW -7.5: the words centred in both eyes).
READY / NOT READY; the pictures are kept (shots/<owner>/board-view-HHMMSS-*.jpg) and every run's measures appended to
state/board-view.jsonl (a "BOARD START scale .. yaw .." line is printed for the caller's record).
Offline re-score of all proof pictures: python rescore_board_view.py [-7.5]

  python board_view.py --owner <stream> --avatar "SDK: M3 edge marks" [--yaw -7.5] [--acquire] [--no-respawn]
"""
import argparse
import shutil
import sys
import time
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import preflight as p  # noqa: E402
import respawn  # noqa: E402
import wear  # noqa: E402

REFERENCE = HERE / "state" / "board-view.jpg"
SEED = HERE.parents[1] / "batch-1206" / "anchor" / "shots" / "near16-aim-left.jpg"
# (hand, input, value, seconds held, seconds waited after) - near6.sh lines 41-45 exactly
ROUTE = [("left", "stick_y", 1.0, 3.5, 4.0), ("right", "stick_x", 0.9, 0.35, 1.0),
         ("left", "stick_y", 1.0, 1.2, 2.0), ("right", "stick_x", -0.9, 0.35, 1.2)]


def yaw_q(deg):
    import math
    return [math.cos(math.radians(deg) / 2), 0.0, math.sin(math.radians(deg) / 2), 0.0]


def route(owner, mid=None):
    """mid(): called after the first turn (before the second leg), with the sticks touched again after it."""
    def touch():
        for hand in ("left", "right"):
            p.call(owner, {"action": "input", "device": hand, "input": "stick_touch", "value": 1})
    touch()
    p.pose(owner, "head", p.HEAD, yaw_q(0.0), 0.3)
    time.sleep(0.4)
    try:
        for i, (hand, name, value, held, after) in enumerate(ROUTE):
            p.call(owner, {"action": "input", "device": hand, "input": name, "value": value, "duration_s": held}, timeout=30)
            time.sleep(after)
            if i == 1 and mid:
                mid()
                touch()
    finally:
        for hand in ("left", "right"):
            p.call(owner, {"action": "input", "device": hand, "input": "stick_touch", "value": 0})


def view(owner, yaw, name):
    eye = wear.Eye(p.call, owner, p.SHOTS / p.safe(owner), p.say, p.HEAD, yaw_q(yaw))
    eye.head_at(0.0)
    time.sleep(0.8)
    return eye.capture(name)[0], eye.folder / f"{name}.jpg"


PX_PER_DEG = 12.5   # the emulated left eye: tangents -1.376..0.839 over 1584 px = 715 px focal length
# the smallest stick pulse turns ~4.5 deg (~60 px, boardview4): fix only beyond 3 deg, else it swings past
FIX_FROM_PX = 3 * PX_PER_DEG
TURN = 0.6          # right stick for the correction: ~40 deg/s (memory vrchat-turn-ramp), slow enough to place
MAX_FIX = 3
MID = HERE / "state" / "board-mid.jpg"
def dx(ref, small):
    """The scene's median horizontal shift against the reference (px; + = the scene moved right, the body faces too far
    left), the median spread of it (a turn moves everything alike; a step aside spreads it), matches."""
    import cv2
    import numpy as np

    def top(im):
        im = cv2.resize(im, (1584, 1728))
        return cv2.cvtColor(im[:int(1728 * 0.55)], cv2.COLOR_BGR2GRAY)
    orb = cv2.ORB_create(3000)
    ka, da = orb.detectAndCompute(top(ref), None)
    kb, db = orb.detectAndCompute(top(small), None)
    if da is None or db is None:
        return None, 0
    good = [m[0] for m in cv2.BFMatcher(cv2.NORM_HAMMING).knnMatch(da, db, k=2) if len(m) == 2 and m[0].distance < 0.75 * m[1].distance]
    if len(good) < 8:
        return None, len(good)
    return float(np.median([kb[g.trainIdx].pt[0] - ka[g.queryIdx].pt[0] for g in good])), len(good)


def fix_yaw(owner, ref, small, kept, name):
    """Run 2026-12-07 (boardview2): the route's two 0.35 s turns at 0.9 left the body 2-3.5 deg off (dx +29, -48 px, dy 0):
    a turn, not a place. Turned back by the right stick at TURN, by picture, up to MAX_FIX times (the gain learnt from
    each pulse). The head stays at its yaw: only the body turns, so a stream's head yaw keeps its meaning."""
    gain = PX_PER_DEG * 40.0   # px per second of push at TURN
    sign = 1.0                 # + stick turns right (flipped if a pulse made it worse)
    log = []
    for i in range(MAX_FIX):
        d, n = dx(ref, small)
        if d is None or abs(d) <= FIX_FROM_PX:
            break
        seconds = min(1.0, max(0.05, abs(d) / gain))
        for hand in ("left", "right"):
            p.call(owner, {"action": "input", "device": hand, "input": "stick_touch", "value": 1})
        p.call(owner, {"action": "input", "device": "right", "input": "stick_x", "value": sign * (TURN if d > 0 else -TURN),
                       "duration_s": seconds}, timeout=30)
        for hand in ("left", "right"):
            p.call(owner, {"action": "input", "device": hand, "input": "stick_touch", "value": 0})
        time.sleep(1.0)
        small, kept = view(owner, 0.0, f"{name}-fix{i}")
        d2, _ = dx(ref, small)
        log.append(f"dx {d:+.0f} px -> turned {'right' if d > 0 else 'left'} {seconds:.2f} s -> dx {d2 if d2 is None else round(d2)}")
        if d2 is not None and abs(d - d2) > 5 and (d - d2) * d > 0:
            gain = abs(d - d2) / seconds
        elif d2 is not None and abs(d2) > abs(d) + 5:
            sign = -sign
    return small, log, kept


# THE GATE (orchestrator 2026-12-07 02:10: "a fair, comparable look at the board", not the same spot). On the yaw-0
# picture: the reference's words box (REF_WORDS, measured on state/board-view.jpg) is mapped into it by the board's
# similarity fit; then, at the stream's head yaw, it must sit whole inside the middle 70 % of BOTH eyes with a margin;
# the board's scale 0.8-1.15 (every word readable size); its yaw within +-5 deg of the reference's.
# The sandbox's eyes (driver.cpp GetProjectionRaw, tangents): left l -1.376 r .839 t -1.376 b .900, right l -.839 r 1.376.
REF_WORDS = (0.521, 0.39, 0.856, 0.515)   # u0, v0, u1, v1 on state/board-view.jpg (boardview3 run 2, 022150-route: the median run, no overlay): "Pens" .. the links, "Info" .. "Ambience"
EYES = {"left": (-1.376, 0.839), "right": (-0.839, 1.376)}
TOP, BOTTOM = -1.376, 0.900
AREA, MARGIN = (0.15, 0.85), 0.02
SCALE_OK, YAW_OK = (0.8, 1.15), 5.0
READ_YAW = -7.5   # the reference words box (bearings -12.5..+27.5 deg) centred in both eyes
RECORD = HERE / "state" / "board-view.jsonl"


def judge(ref, small, yaw=0.0):
    """dict: scale, yaw_deg (the board's bearing minus the reference's; + = board further right), box per eye at head
    `yaw` (u0, u1, v0, v1), ok, why. small is a yaw-0 picture (left eye)."""
    import math
    import cv2
    import numpy as np

    def g(im):
        return cv2.cvtColor(cv2.resize(im, (1584, 1728)), cv2.COLOR_BGR2GRAY)
    out = {"scale": None, "yaw_deg": None, "box": None, "ok": False, "why": ""}
    orb = cv2.ORB_create(4000)
    ka, da = orb.detectAndCompute(g(ref), None)
    kb, db = orb.detectAndCompute(g(small), None)
    if da is None or db is None:
        out["why"] = "no features"
        return out
    good = [m[0] for m in cv2.BFMatcher(cv2.NORM_HAMMING).knnMatch(da, db, k=2) if len(m) == 2 and m[0].distance < 0.75 * m[1].distance]
    A = np.float32([ka[m.queryIdx].pt for m in good]).reshape(-1, 2)
    B = np.float32([kb[m.trainIdx].pt for m in good]).reshape(-1, 2)
    # only the words area's own features (a wider region mixed in the poster behind the board and read 025042 at 0.961
    # where its words measure 0.874 by hand)
    u0, v0, u1, v1 = REF_WORDS
    board = ((A[:, 0] > (u0 - 0.02) * 1584) & (A[:, 0] < (u1 + 0.02) * 1584) & (A[:, 1] > (v0 - 0.02) * 1728)
             & (A[:, 1] < (v1 + 0.02) * 1728)) if len(A) else np.zeros(0, bool)
    if board.sum() < 20:
        out["why"] = f"board not found ({int(board.sum())} matches on it)"
        return out
    M, inl = cv2.estimateAffinePartial2D(A[board], B[board], method=cv2.RANSAC, ransacReprojThreshold=4)
    if M is None or inl.sum() < 12:
        out["why"] = "board not found (no consistent fit)"
        return out
    s = float(np.hypot(M[0, 0], M[1, 0]))
    corners = np.float32([[REF_WORDS[0], REF_WORDS[1]], [REF_WORDS[2], REF_WORDS[1]], [REF_WORDS[0], REF_WORDS[3]],
                          [REF_WORDS[2], REF_WORDS[3]]]) * [1584, 1728]
    mapped = cv2.transform(corners[None], M)[0] / [1584, 1728]
    l, r = EYES["left"]
    tan_u = lambda u: l + u * (r - l)                            # left eye, yaw 0
    bearing = lambda u: math.degrees(math.atan(tan_u(u)))       # + = right of the head's facing
    ref_mid = bearing((REF_WORDS[0] + REF_WORDS[2]) / 2)
    now_mid = bearing(float(mapped[:, 0].mean()))
    out["scale"], out["yaw_deg"] = round(s, 3), round(now_mid - ref_mid, 1)
    box, why = {}, []
    a0 = [bearing(float(u)) for u in (mapped[:, 0].min(), mapped[:, 0].max())]
    tv = [TOP + float(v) * (BOTTOM - TOP) for v in (mapped[:, 1].min(), mapped[:, 1].max())]
    for eye, (el, er) in EYES.items():
        # the head turned by `yaw` (left +): a bearing b is seen at b + yaw (eye offset ~3 cm: <1 deg at 2 m, in MARGIN)
        us = [(math.tan(math.radians(b + yaw)) - el) / (er - el) for b in a0]
        vs = [(t - TOP) / (BOTTOM - TOP) for t in tv]
        box[eye] = [round(us[0], 3), round(us[1], 3), round(vs[0], 3), round(vs[1], 3)]
        if not (AREA[0] + MARGIN <= us[0] and us[1] <= AREA[1] - MARGIN and AREA[0] + MARGIN <= vs[0] and vs[1] <= AREA[1] - MARGIN):
            why.append(f"words outside the {eye} eye's reading area (u {us[0]:.2f}-{us[1]:.2f}, v {vs[0]:.2f}-{vs[1]:.2f})")
    out["box"] = box
    if not SCALE_OK[0] <= s <= SCALE_OK[1]:
        why.append(f"board scale {s:.3f} outside {SCALE_OK}")
    if abs(out["yaw_deg"]) > YAW_OK:
        why.append(f"board yaw {out['yaw_deg']:+.1f} deg beyond +-{YAW_OK}")
    out["ok"], out["why"] = not why, "; ".join(why)
    return out


def board_view(a):
    """NotReady unless the gate passes; returns the fact line. Every run's measures go to state/board-view.jsonl."""
    import cv2
    if not a.no_respawn:
        p.step_respawn(a)
    name = time.strftime("board-view-%H%M%S")
    if not REFERENCE.exists():
        REFERENCE.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(SEED, REFERENCE)
    ref = cv2.imread(str(REFERENCE))
    # boardview3 run 5: the first turn ran 18 deg long, the second leg went elsewhere (scale 0.88: ~25 cm back) and the
    # final yaw fix righted only the view. After the first turn the body is turned back against the mid-route view of the
    # first run that passed everything (state/board-mid.jpg; none yet = no mid fix, this run's mid view may become it).
    mid_seen = []

    def mid():
        small, kept = view(a.owner, 0.0, name + "-mid")
        if MID.exists():
            small, fixes, kept = fix_yaw(a.owner, cv2.imread(str(MID)), small, kept, name + "-mid")
            for line in fixes:
                p.say(f"  board_view mid-route: {line}")
        mid_seen.append(kept)
    route(a.owner, mid)
    # the turn is corrected at yaw 0 (the reference's head yaw), then the head goes to the stream's yaw for the picture
    small, kept = view(a.owner, 0.0, name + "-route")
    small, fixes, kept = fix_yaw(a.owner, ref, small, kept, name)
    for line in fixes:
        p.say(f"  board_view: {line}")
    px, n = respawn.shift(ref, small)   # THE picture: the last yaw-0 view, as the reference was taken
    j = judge(ref, small, a.yaw)
    if a.yaw:   # then the head to the stream's yaw (its picture kept beside)
        view(a.owner, a.yaw, name + f"-yaw{a.yaw:g}")
    shown = (f"board scale {j['scale']}, yaw {j['yaw_deg']:+} deg, shift {px if px is None else round(px, 1)} px over {n}"
             if j["scale"] is not None else j["why"])
    if fixes:
        shown += f", after {len(fixes)} turn fix(es)"
    record(a.owner, kept, a.yaw, j, px, n, len(fixes))
    if not j["ok"]:
        raise p.NotReady(f"board view not usable: {j['why']} ({shown}); picture {kept}, reference {REFERENCE}")
    if not MID.exists() and mid_seen:
        shutil.copyfile(mid_seen[-1], MID)
        shown += f"; its mid-route view is now {MID}"
    line = f"board in view ({shown}), head yaw {a.yaw}, words box {j['box']}; picture {kept}"
    p.fact("board_view", line)
    print(f"BOARD START scale {j['scale']} yaw {j['yaw_deg']:+} deg head {a.yaw:g}", flush=True)
    return line


def record(owner, picture, yaw, j, px, n, fixes):
    import json
    try:
        with open(RECORD, "a", encoding="utf-8") as f:
            f.write(json.dumps({"time": time.strftime("%Y-%m-%dT%H:%M:%S"), "owner": owner, "picture": str(picture),
                                "head_yaw": yaw, "scale": j["scale"], "yaw_deg": j["yaw_deg"], "box": j["box"],
                                "shift_px": px, "matches": n, "turn_fixes": fixes, "ok": j["ok"], "why": j["why"]}) + "\n")
    except OSError:
        pass


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--owner", required=True)
    ap.add_argument("--avatar", required=True, help='must stay worn, e.g. "SDK: M3 edge marks"')
    ap.add_argument("--yaw", type=float, default=READ_YAW, help="head yaw for reading (left +); default centres the words in both eyes")
    ap.add_argument("--acquire", action="store_true")
    ap.add_argument("--wait", type=float, default=7000)
    ap.add_argument("--no-respawn", action="store_true", help="skip step 1 (only when the avatar was just respawned)")
    ap.add_argument("--dry-run", action="store_true", help="print the steps, touch nothing")
    a = ap.parse_args(argv)
    if a.dry_run:
        print("board_view dry run:", "respawn ->" if not a.no_respawn else "", "route", ROUTE, f"-> head yaw {a.yaw} -> one picture vs",
              REFERENCE if REFERENCE.exists() else SEED, f"(gate: words box in the middle 70% of both eyes at that yaw, scale {SCALE_OK}, board yaw +-{YAW_OK} deg)")
        return 0
    p.T0 = time.monotonic()
    p.DEADLINE[0] = p.T0 + p.BUDGET_S
    p.FACTS.clear()
    try:
        if p.eac_stuck():
            raise p.NotReady("EAC marked for deletion: reboot needed")
        wear.CHILD_ENV = p.child_env(a.owner)
        st, _ = p.step_turn(a)
        f, problem = p.vrchat_facts(st)
        if problem:
            raise p.NotReady(f"no usable VRChat ({problem}); board_view never launches")
        board_view(a)
        import psutil
        ok, detail = wear.worn(p.oscquery, f["pid"], psutil.Process(f["pid"]).create_time(), a.avatar)
        if not ok:
            raise p.NotReady(f"{a.avatar} is not worn ({detail})")
        result = "READY"
    except p.NotReady as error:
        result = f"NOT READY: {error}"
    except Exception as error:
        result = f"NOT READY: {type(error).__name__}: {str(error)[:300]}"
    print()
    print(f"{result}  ({time.monotonic() - p.T0:.0f} s)")
    for k, v in p.FACTS.items():
        print(f"  {k}: {v}")
    return 0 if result == "READY" else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
