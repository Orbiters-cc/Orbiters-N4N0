"""The built-in translator's memory and speed, A/B (batch 1230, stream "memory"): `examples/translate_memory` run in turns with the
decoder as downloaded (`--whole`) and in parts (`--parts n`), on a private copy of the models (never the app's own folder).

    python scripts/translate-memory-ab.py --exe <translate_memory.exe> --models <private models folder> --out <folder>
        [--rounds 5] [--lines 24] [--variants whole,8] [--max-load 25]

Each run prints the private bytes loaded, after translating, rested, its peak, ms a line and the reload (load and first line after the
translator was let go). The table: median of each per variant.
"""
import argparse, os, re, statistics, subprocess, sys, time
import psutil

def quiet(max_load):
    while True:
        if os.path.exists(r"C:\\Users\\Enzo\\.orbiters-build\\STOP"):
            sys.exit("STOP raised")
        if psutil.cpu_percent(interval=1.0) <= max_load:
            return
        time.sleep(2)

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--models", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--lines", type=int, default=24)
    ap.add_argument("--variants", default="whole,8")
    ap.add_argument("--max-load", type=float, default=25)
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    env = dict(os.environ, ORBITERS_TRANSLATE_MODELS=a.models, ORBITERS_ONNXRUNTIME=os.path.join(os.path.dirname(os.path.abspath(a.exe)), "onnxruntime.dll"))
    got = {}
    for r in range(a.rounds):
        for v in a.variants.split(","):
            quiet(a.max_load)
            flags = ["--whole"] if v == "whole" else ["--parts", v]
            out = subprocess.run([a.exe, "--threads", "2", "--lines", str(a.lines), "--reload", *flags], capture_output=True, text=True, env=env).stdout
            open(os.path.join(a.out, f"{v}-{r}.txt"), "w", encoding="utf-8").write(out)
            row = {}
            for key, label in [("loaded", "loaded "), ("translating", "after batches of 8"), ("rested", "rested "), ("dropped", "dropped")]:
                m = re.search(re.escape(label) + r"\s*private\s+([\d.]+)", out)
                if m: row[key] = float(m.group(1))
            m = re.search(r"peak private\s+([\d.]+) MB\s*\n[^\n]*\n?.*?rested", out, re.S)
            peaks = [float(x) for x in re.findall(r"peak private\s+([\d.]+)", out)]
            # The peak while translating: the last before "dropped" (the reload's own load comes after).
            lines = out.splitlines()
            idx = next(i for i, l in enumerate(lines) if l.startswith("dropped"))
            row["peak"] = max(float(x) for l in lines[:idx] for x in re.findall(r"peak private\s+([\d.]+)", l))
            m = re.search(r"\((\d+) ms a line\)", out); row["ms_line"] = float(m.group(1))
            m = re.search(r"loaded in (\d+) ms", out); row["load_ms"] = float(m.group(1))
            m = re.search(r"reload (\d+) ms, then the first line: (\d+) ms", out); row["reload_ms"] = float(m.group(1)); row["first_after_reload_ms"] = float(m.group(2))
            got.setdefault(v, []).append(row)
            print(v, r, row, flush=True)
    print("variant | " + " | ".join(["loaded", "translating", "peak", "rested", "ms_line", "load_ms", "first_after_reload_ms"]))
    for v, rows in got.items():
        print(v, "|", " | ".join(f"{statistics.median(x[k] for x in rows):.0f}" for k in ["loaded", "translating", "peak", "rested", "ms_line", "load_ms", "first_after_reload_ms"]))

if __name__ == "__main__":
    main()
