# Per-motion offsets of a held-film run from the recorder's differential looks ("k":"d"), which main and the joint solve both write:
# the worst mark's distance (mrad) between where N4N0's marks were found on VRChat's panel in the eye picture and where the camera
# tools put them; a look counts with 4+ marks found. Motions: the guide's step records ("k":"s"), played motion k = step k+1.
# python score_d.py <turn folder>   -> one table per run of held-film.json
import json, math, os, statistics, sys


def pct(v, q):
    v = sorted(v)
    return v[min(len(v) - 1, max(0, math.ceil(len(v) * q) - 1))] if v else float("nan")


def score(path, played):
    steps, looks, lost = [], [], []
    for line in open(path, encoding="utf-8"):
        if not line.strip():
            continue
        r = json.loads(line)
        k = r.get("k")
        if k == "s":
            steps.append(r["t"])
        elif k == "d":
            mr = [x for x in (r.get("mr") or []) if x is not None]
            if mr and (r.get("nm") or 0) >= 4:
                looks.append((r["t"], max(mr)))
            else:
                lost.append(r["t"])
    bounds = steps + [float("inf")]
    out = []
    for p in played:
        i = p["k"] + 1
        if i >= len(steps) or p.get("skipped"):
            out.append((p["name"], None, 0, 0))
            continue
        seg = [e for t, e in looks if steps[i] <= t < bounds[i + 1]]
        nl = sum(1 for t in lost if steps[i] <= t < bounds[i + 1])
        out.append((p["name"], seg, len(seg), nl))
    return out


def main():
    turn = sys.argv[1]
    rep = json.load(open(os.path.join(turn, "held-film.json"), encoding="utf-8"))
    for r in rep["runs"]:
        if "file" not in r:
            print(f"{r['label']}/{r['half']}: {r.get('skipped', 'no file')}")
            continue
        path = os.path.join(turn, f"{r['label']}-{r['half']}", r["file"])
        print(f"== {r['label']}/{r['half']} {r['file']} held: {r.get('held')} -> {r.get('held_end')}")
        print(f"{'motion':>20} | looks | lost | p50 / p95 / max mrad")
        for name, seg, n, nl in score(path, r["played"]):
            if not seg:
                print(f"{name:>20} | {n:5d} | {nl:4d} | -")
            else:
                print(f"{name:>20} | {n:5d} | {nl:4d} | {statistics.median(seg):.2f} / {pct(seg, 0.95):.2f} / {max(seg):.2f}")


if __name__ == "__main__":
    main()
