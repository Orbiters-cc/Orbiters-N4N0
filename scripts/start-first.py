"""A start with nothing compiled on disk (batch 1230 round 2): the window's first start after an install, with and without
the setup's GPU warm-up (`--prepare-gpu`) before it.

    python scripts/start-first.py --exe <folder> --seed <used sandbox> --out <folder> [--runs 8] [--gpu graphics-card]

Each run copies the seed sandbox, removes what a first run has not got (`cache/shaders`, the GPUs seen `cache/gpus.json`),
then, in turn, starts the app at once ("empty") or after `--prepare-gpu` has ended ("prepared"). Sandboxed (`--sandbox`),
never the installed app; refused while VRChat or SteamVR runs (start-bench's rules). Prints launch-to-visible per run.
"""
import argparse, importlib.util, os, shutil, statistics, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("start_bench", os.path.join(HERE, "start-bench.py"))
bench = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bench)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--seed", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--runs", type=int, default=8)
    ap.add_argument("--gpu", default="graphics-card")
    ap.add_argument("--max-load", type=float, default=15.0)
    a = ap.parse_args()
    exe = bench.program_of(a.exe)
    os.makedirs(a.out, exist_ok=True)
    trace = os.path.join(a.out, "trace.tsv")
    got = {"empty": [], "prepared": []}
    for i in range(a.runs):
        for kind in ("empty", "prepared"):
            while True:
                busy = bench.busy_host()
                load = bench.graphics_card_load()
                if not busy and (load is None or load <= a.max_load):
                    break
                time.sleep(2)
            box = os.path.join(a.out, f"box-{kind}")
            shutil.rmtree(box, ignore_errors=True)
            shutil.copytree(a.seed, box, ignore=shutil.ignore_patterns("logs", "*.lock"))
            bench.set_gpu(box, a.gpu)
            shutil.rmtree(os.path.join(box, "cache", "shaders"), ignore_errors=True)
            try:
                os.remove(os.path.join(box, "cache", "gpus.json"))
            except FileNotFoundError:
                pass
            prep = None
            if kind == "prepared":
                t = time.time()
                r = subprocess.run([exe, "--prepare-gpu", "--sandbox", box], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                   stderr=subprocess.PIPE, timeout=120, creationflags=0x08000000)
                prep = (time.time() - t) * 1000
                if r.returncode != 0:
                    print("prepare failed", r.returncode, r.stderr[-400:])
            t_launch, visible, service, window = bench.one_run(exe, box, trace, "Home", 2.5)
            ms = (visible - t_launch) * 1000 if visible else None
            got[kind].append(ms)
            shaders = len(os.listdir(os.path.join(box, "cache", "shaders"))) if os.path.isdir(os.path.join(box, "cache", "shaders")) else 0
            print(f"{i} {kind}: launch to visible {ms and round(ms)} ms" + (f" (prepare took {prep:.0f} ms)" if prep else "") + f", shaders kept {shaders}", flush=True)
    for k, v in got.items():
        v = sorted(x for x in v if x)
        if v:
            print(f"{k}: median {statistics.median(v):.0f} worst {v[-1]:.0f} ms over {len(v)}")


if __name__ == "__main__":
    sys.exit(main())
