"""Side by side, the start benches' `runs.tsv` (scripts/start-bench.py): median and worst per stage, in ms.

    python scripts/start-compare.py <label>=<runs.tsv> [<label>=<runs.tsv> ...] [--kind warm|cold] [--p90]

A run whose service line was another run's (a process number come back: "window born after service" over 5 s, a bench
fault fixed since) keeps its window's stages and loses the ones counted from the service.
"""
import statistics
import sys

ORDER = [
    "launch to visible", "launch to presented", "window born after service", "main", "linked", "event loop", "adapters",
    "device", "renderer", "surface", "fonts", "pipelines", "app made", "frame", "drawn", "presented", "visible",
    "service one instance", "service settings", "service controller started", "service window started",
    "service listening", "service ready", "load", "gpu load",
]


def read(path, kind):
    rows = []
    with open(path, encoding="utf-8") as h:
        for line in h:
            parts = line.rstrip("\n").split("\t")
            if len(parts) < 4 or parts[1] != kind:
                continue
            st = {}
            for kv in parts[3:]:
                k, _, v = kv.rpartition("=")
                st[k] = float(v)
            if st.get("window born after service", 0) > 5000:
                for k in list(st):
                    if k.startswith("launch to") or k.startswith("service ") or k == "window born after service":
                        del st[k]
            rows.append(st)
    return rows


def cell(values, p90):
    if not values:
        return "–"
    v = sorted(values)
    mid = statistics.median(v)
    if p90:
        q = v[min(len(v) - 1, int(round(0.9 * (len(v) - 1))))]
        return f"{mid:.0f} / {q:.0f} / {v[-1]:.0f}"
    return f"{mid:.0f} / {v[-1]:.0f}"


def main():
    args = sys.argv[1:]
    kind = "warm"
    p90 = "--p90" in args
    if "--kind" in args:
        kind = args[args.index("--kind") + 1]
    sets = []
    for a in args:
        if "=" in a and not a.startswith("--"):
            label, path = a.split("=", 1)
            sets.append((label, read(path, kind)))
    keys = [k for k in ORDER if any(k in st for _, rows in sets for st in rows)]
    head = "median / p90 / worst" if p90 else "median / worst"
    print(f"| {kind}, ms ({head}) | " + " | ".join(f"{label} ({len(rows)} runs)" for label, rows in sets) + " |")
    print("|---|" + "---|" * len(sets))
    for k in keys:
        print(f"| {k} | " + " | ".join(cell([st[k] for st in rows if k in st], p90) for _, rows in sets) + " |")


if __name__ == "__main__":
    sys.exit(main())
