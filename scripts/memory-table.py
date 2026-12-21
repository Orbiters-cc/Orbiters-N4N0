"""Tables of `memory-bench.py`'s results: `python scripts/memory-table.py base.json [after.json]` (markdown, one row per state and mode)."""
import json, sys
sys.stdout.reconfigure(encoding="utf-8")
base = json.load(open(sys.argv[1]))
after = json.load(open(sys.argv[2])) if len(sys.argv) > 2 else None
names = {"lite": "Optimized", "normal": "Normal", "best_look": "Best looking"}
def cell(r, k):
    return f"{r['ALL'][k]:.0f}"
def procs(r):
    return ", ".join(f"{role} {v['commit']:.0f}/{v['dedicated']:.0f}" + (f" [{'+'.join(v['libraries'])}]" if v['libraries'] else "") for role, v in sorted(r.items()) if role != "ALL")
if after is None:
    print("| state | mode | commit MB | private WS MB | working set MB | dedicated VRAM MB | shared VRAM MB | threads | processes: commit/dedicated [graphics] |")
    print("|---|---|---|---|---|---|---|---|---|")
    for key, v in base.items():
        state, mode = key.split("/")
        r = v["roles"]
        print(f"| {state} | {names[mode]} | {cell(r,'commit')} | {cell(r,'private_ws')} | {cell(r,'ws')} | {cell(r,'dedicated')} | {cell(r,'shared')} | {cell(r,'threads')} | {procs(r)} |")
else:
    print("| state | mode | commit MB before → after (×) | private WS MB | dedicated VRAM MB | shared VRAM MB | processes after |")
    print("|---|---|---|---|---|---|---|")
    for key, v in base.items():
        if key not in after: continue
        state, mode = key.split("/")
        b, a = v["roles"]["ALL"], after[key]["roles"]["ALL"]
        f = lambda k: f"{b[k]:.0f} → {a[k]:.0f}" + (f" ({a[k]/b[k]:.2f})" if b[k] >= 1 else "")
        print(f"| {state} | {names[mode]} | {f('commit')} | {f('private_ws')} | {f('dedicated')} | {f('shared')} | {procs(after[key]['roles'])} |")
