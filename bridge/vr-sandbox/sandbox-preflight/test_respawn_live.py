"""Live proof of `preflight.py respawn` (one turn, no launch). Twice: walk away (left stick; the walk itself is checked by
the view's feature shift, a second walk style when the first did not move), then `respawn`, which must match the spawn
reference. Then post. Usage: python test_respawn_live.py [--owner ...]"""
import sys
import time

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
import preflight as p  # noqa: E402
import respawn  # noqa: E402
import wear  # noqa: E402

OWNER = sys.argv[sys.argv.index("--owner") + 1] if "--owner" in sys.argv else "b1207/sandbox-preflight"
AV = "SDK: M3 edge marks"
FOLDER = p.SHOTS / p.safe(OWNER) / time.strftime("respawn-proof-%H%M%S")


def stick(hand, axis, value, seconds, touch=False):
    if touch:
        p.call(OWNER, {"action": "input", "device": hand, "input": "stick_touch", "value": 1})
    p.call(OWNER, {"action": "input", "device": hand, "input": "stick_" + axis, "value": value, "duration_s": seconds}, timeout=30)
    if touch:
        p.call(OWNER, {"action": "input", "device": hand, "input": "stick_touch", "value": 0})
    time.sleep(0.8)


def view(eye, name):
    wear.poses(eye, p.LEFT, p.RIGHT)
    return eye.capture(name)[0]


def walk_away(eye, round_):
    a = view(eye, f"r{round_}-0-start")
    styles = [("plain", False), ("with stick_touch", True)]
    for style, touch in styles:
        # short, toward the house in front of the spawn: run 2 of 12-06 20:37 walked 4 s after a turn into the forest's
        # edge and the world itself put the avatar back at spawn before the respawn's first picture
        stick("left", "y", 1.0, 1.5 if not touch else 2.0, touch)   # 20:54: a strafe moved nothing twice
        b = view(eye, f"r{round_}-1-walked-{style.replace(' ', '_')}")
        same, px, n = respawn.same_place(a, b)
        p.say(f"walk {round_} ({style}): {'DID NOT MOVE' if same else 'moved'} (shift {px} px, {n} matches)")
        if not same:
            return style
    return None


p.T0 = time.monotonic()
p.DEADLINE[0] = p.T0 + 1200
got = p.sandbox.acquire_turn(OWNER, wait_s=7000, say=lambda *x, **k: p.say(*x))
p.say("turn granted", got.get("vrchat"))
eye = wear.Eye(p.call, OWNER, FOLDER, p.say, p.HEAD, [1.0, 0.0, 0.0, 0.0])
results = []
for round_ in (1, 2):
    walked = walk_away(eye, round_)
    if not walked:
        results.append(f"round {round_}: the walk did not move the avatar")
        continue
    p.T0 = time.monotonic()
    p.DEADLINE[0] = p.T0 + p.BUDGET_S
    p.FACTS.clear()
    code = p.main(["respawn", "--owner", OWNER, "--avatar", AV])
    fact = p.FACTS.get("respawn", "")
    proven = code == 0 and "away from spawn" in fact
    results.append(f"round {round_} (walk {walked}): {'PROVEN' if proven else 'NOT PROVEN'} {fact}")
note = "respawn proof: " + " / ".join(results)
p.main(["post", "--owner", OWNER, "--note", note[:400]])
print(note)
