"""Group exported reports by message (digits and long hex replaced). usage: python -I group.py <folder>
Reads <folder>/raw.jsonl; writes groups.json (one entry per group, with every report id) and rows.json (id -> report);
prints a compact table: gid tool sev n users first last versions | error type | message start."""
import collections
import json
import os
import re
import sys

folder = sys.argv[1]
rows = [json.loads(l) for l in open(os.path.join(folder, "raw.jsonl"), encoding="utf-8") if l.startswith("{")]


def key(message):
    s = (message or "")[:160]
    s = re.sub(r"[0-9a-fA-F]{8,}", "H", s)
    return re.sub(r"[0-9]+", "N", s)


def version(r):
    b = r["bi"] or {}
    if isinstance(b, str):
        try:
            b = json.loads(b)
        except ValueError:
            b = {}
    return str(b.get("toolVersion") or "?")


groups = collections.OrderedDict()
for r in rows:
    groups.setdefault((r["tool"], r["sev"], r["kind"], r["etype"], key(r["message"])), []).append(r)

out = []
for gid, (k, rs) in enumerate(sorted(groups.items(), key=lambda kv: (kv[0][0], -len(kv[1]))), 1):
    out.append(dict(gid=gid, tool=k[0], sev=k[1], kind=k[2], etype=k[3], k=k[4], n=len(rs),
                    users=len({r["uid"] for r in rs}), first=min(r["at"] for r in rs)[:16],
                    last=max(r["at"] for r in rs)[:16], versions=sorted({version(r) for r in rs}),
                    ids=[r["id"] for r in rs]))
json.dump(out, open(os.path.join(folder, "groups.json"), "w", encoding="utf-8"), ensure_ascii=False)
json.dump({r["id"]: r for r in rows}, open(os.path.join(folder, "rows.json"), "w", encoding="utf-8"), ensure_ascii=False)

by_id = {r["id"]: r for r in rows}
for g in out:
    v = g["versions"]
    vs = ",".join(v) if len(v) < 5 else "%s..%s(%d)" % (v[0], v[-1], len(v))
    m = by_id[g["ids"][-1]]["message"].replace("\n", " ")
    print(g["gid"], g["tool"], g["sev"][:1], g["n"], g["users"], g["first"][5:], g["last"][5:], vs, "|", g["etype"][:40], "|", m[:170])
c = collections.Counter()
for g in out:
    c[g["tool"]] += g["n"]
print("TOTAL", len(rows), "reports,", len(out), "groups,", dict(c))
