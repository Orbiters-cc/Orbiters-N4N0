"""The sandbox's hive and the service's stall before its log (batch 1230 round 2): launches back to back on one sandbox,
as the start bench makes them, with or without first waiting until the sandbox's registry hive is free (no process
has it loaded: the file opens with no sharing), and the time that wait took.

    python scripts/start-hive-wait.py --seed <used sandbox> --out <folder> --runs 25 name=<exe folder> [...]

Each build runs twice in turn, `<name>-nowait` and `<name>-wait`, each in its own copy of the seed. Prints each
launch's wait and the service's time from main to its log (the sandbox's folders and registry), and per
configuration the median, worst and launches over 100 ms.
"""
import argparse, ctypes, importlib.util, os, shutil, statistics, sys, time
from ctypes import wintypes

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("start_bench", os.path.join(HERE, "start-bench.py"))
bench = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bench)

k32 = ctypes.WinDLL("kernel32", use_last_error=True)
k32.CreateFileW.restype = wintypes.HANDLE
k32.CreateFileW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p, wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE]
INVALID = wintypes.HANDLE(-1).value


def hive_free(path):
    # GENERIC_READ, no sharing, OPEN_EXISTING: fails while the registry holds the hive loaded.
    h = k32.CreateFileW(path, 0x80000000, 0, None, 3, 0x80, None)
    if h == INVALID or h is None:
        return False
    k32.CloseHandle(h)
    return True


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--runs", type=int, default=25)
    ap.add_argument("--max-load", type=float, default=15.0)
    ap.add_argument("builds", nargs="+")
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    trace = os.path.join(a.out, "trace.tsv")
    configs = []
    for b in a.builds:
        name, exe = b.split("=", 1)
        for wait in (False, True):
            box = os.path.join(a.out, f"box-{name}-{'wait' if wait else 'nowait'}")
            shutil.rmtree(box, ignore_errors=True)
            shutil.copytree(a.seed, box, ignore=shutil.ignore_patterns("logs", "*.lock"))
            configs.append((f"{name}-{'wait' if wait else 'nowait'}", exe, box, wait))
    got = {c[0]: [] for c in configs}
    for name, exe, box, wait in configs:
        hive = os.path.join(box, "account", "registry.hive")
        for i in range(a.runs):
            while bench.busy_host() or (bench.graphics_card_load() or 0) > a.max_load:
                time.sleep(2)
            waited = None
            if wait:
                t0 = time.time()
                while not hive_free(hive) and time.time() - t0 < 10:
                    time.sleep(0.002)
                waited = (time.time() - t0) * 1000
            else:
                free = hive_free(hive)
                waited = 0.0 if free else -1.0  # -1: the hive was still loaded at launch
            _, _, service, _ = bench.one_run(bench.program_of(exe), box, trace, "Home", 1.0)
            if not service:
                continue
            st = service["stages"]
            region = st.get("log", 0) - st.get("main", 0)
            got[name].append((region, waited))
            print(f"{name} {i}: hive wait {waited:.0f} ms, main to log {region:.0f} ms", flush=True)
    for name, v in got.items():
        r = sorted(x for x, _ in v)
        held = sum(1 for _, w in v if w is not None and (w < 0 or w > 5))
        print(f"{name}: {len(r)} launches, main to log median {statistics.median(r):.1f} worst {r[-1]:.1f} ms, over 100 ms: "
              f"{sum(x > 100 for x in r)}; hive still loaded at launch (or waited over 5 ms): {held}")


if __name__ == "__main__":
    sys.exit(main())
