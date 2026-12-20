"""The service's stall before its log (batch 1230 round 2): launches of several builds in turn, at the same time of day,
each in its own copy of one sandbox, and how long each service took from its birth to its log (its `log` start stage).

    python scripts/start-stall.py --seed <used sandbox> --out <folder> --runs 40 name=<exe folder> [name=<exe folder> ...]

A launch as the start bench makes it (`start-bench.py`'s `one_run`, sandboxed, refused while VRChat or SteamVR runs),
settled 1 s. Prints each build's median, worst and launches over 100 ms, and the stage where each slow one spent it.
"""
import argparse, importlib.util, os, shutil, statistics, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("start_bench", os.path.join(HERE, "start-bench.py"))
bench = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bench)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--runs", type=int, default=40)
    ap.add_argument("--max-load", type=float, default=25.0)
    ap.add_argument("builds", nargs="+")
    a = ap.parse_args()
    builds = [b.split("=", 1) for b in a.builds]
    os.makedirs(a.out, exist_ok=True)
    trace = os.path.join(a.out, "trace.tsv")
    boxes = {}
    for name, _ in builds:
        boxes[name] = os.path.join(a.out, f"box-{name}")
        shutil.rmtree(boxes[name], ignore_errors=True)
        shutil.copytree(a.seed, boxes[name], ignore=shutil.ignore_patterns("logs", "*.lock"))
    got = {name: [] for name, _ in builds}
    for i in range(a.runs):
        for name, exe in builds:
            while bench.busy_host() or (bench.graphics_card_load() or 0) > a.max_load:
                time.sleep(2)
            t, visible, service, _ = bench.one_run(bench.program_of(exe), boxes[name], trace, "Home", 1.0)
            if not service:
                continue
            st = service["stages"]
            log = st.get("log")
            got[name].append((log, st, (visible - t) * 1000 if visible else None))
            if log and log > 100:
                print(f"{i} {name}: log at {log:.0f} ms: {st}", flush=True)
    for name, v in got.items():
        logs = sorted(x for x, _, _ in v if x)
        seen = sorted(x for _, _, x in v if x)
        p90 = seen[min(len(seen) - 1, int(0.9 * len(seen)))] if seen else 0
        print(f"{name}: {len(logs)} launches, log at median {statistics.median(logs):.1f} worst {logs[-1]:.1f} ms, over 100 ms: {sum(x > 100 for x in logs)}; "
              f"visible at median {statistics.median(seen) if seen else 0:.0f} p90 {p90:.0f} worst {seen[-1] if seen else 0:.0f} ms")


if __name__ == "__main__":
    sys.exit(main())
