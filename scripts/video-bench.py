"""The hand player's start and playing cost, many runs (batch 1230, stream "video").

    python -I scripts/video-bench.py <orbiters-desktop.exe> <out folder> [--runs N] [--cases first,again,viewer,direct,cost]

Each run is a new process of `orbiters-desktop --hand-player-test --bench ...` (the harness's private folders), with
`ORBITERS_PLAYER_TOOLS` naming `<out folder>/tools` (yt-dlp and Deno there; the hand player's kept answers and yt-dlp's
cache there too since batch 1230). Cases:

- first:  Play pressed on a video this computer never searched (its kept answer removed; yt-dlp's cache kept, as after
          any earlier video). One video per run, all different.
- listed: like first, but a list of videos showed 2 s before the press (since batch 1230 a yt-dlp waits then for the
          address; the video itself is not looked up ahead). Another video than first's.
- again:  the same video pressed again in another process right after (the window after the headset, or a restart).
- viewer: a person near watching the same video (a viewer's session) right after its owner's press.
- direct: a direct file link (a progressive MP4 address) opened as it is.
- cost:   20 s each of a 720p video visible, hidden under a menu and paused: CPU, memory and GPU of the process.

Writes `<out>/runs.jsonl` (one line a run, with the case) and prints medians and spreads per stage.
"""
import json, os, statistics, subprocess, sys, threading, time, csv, io

VIDEOS = ["dQw4w9WgXcQ", "kJQP7kiw5Fk", "YQHsXMglC9A", "JGwWNGJdvx8", "RgKAFK5djSk", "OPf0YbXqDm0", "fJ9rUzIMcZQ",
          "hT_nvWreIhg", "60ItHLz5WEA", "CevxZvSJLk8", "pRpeEdMmmQ0", "9bZkp7q19f0", "2Vv-BfVoq4g", "lp-EO5I60KA"]


def main():
    exe, out = sys.argv[1], sys.argv[2]
    runs = int(arg("--runs", "10"))
    cases = arg("--cases", "first,again,viewer,direct,cost").split(",")
    tools = os.path.join(out, "tools")
    env = dict(os.environ, ORBITERS_PLAYER_TOOLS=tools, RUST_BACKTRACE="0")
    log = open(os.path.join(out, "runs.jsonl"), "a", encoding="utf-8")
    rows = []

    def bench(*args, case):
        t = time.time()
        p = subprocess.run([exe, "--hand-player-test", "--bench", *args], capture_output=True, text=True, encoding="utf-8", errors="replace", env=env, timeout=180)
        lines = [l for l in p.stdout.splitlines() if l.startswith("{")]
        if not lines:
            print(f"  {case}: no result (exit {p.returncode}) {p.stderr.strip()[-300:]}", flush=True)
            return None
        row = json.loads(lines[-1])
        row["bench"] = case
        row["wall_ms"] = int((time.time() - t) * 1000)
        row["at"] = time.strftime("%H:%M:%S")
        log.write(json.dumps(row) + "\n")
        log.flush()
        rows.append(row)
        print(f"  {case}: {row}", flush=True)
        return row

    answers = os.path.join(tools, "answers.json")
    for i in range(runs):
        vid = VIDEOS[i % len(VIDEOS)]
        if "first" in cases:
            if os.path.exists(answers):
                os.remove(answers)
            bench("press", vid, case="first")
        if "listed" in cases:
            if os.path.exists(answers):
                os.remove(answers)
            bench("press", VIDEOS[(i + 7) % len(VIDEOS)], "--listed", "2000", case="listed")
        if "again" in cases:
            bench("press", vid, case="again")
        if "viewer" in cases:
            bench("press", vid, "--viewer", case="viewer")
    if "direct" in cases:
        url = direct_address(tools, VIDEOS[0])
        for i in range(runs):
            bench("direct", url, case="direct")
    if "cost" in cases:
        cost(exe, env, log, rows)
    summary(rows)


def arg(flag, default):
    return sys.argv[sys.argv.index(flag) + 1] if flag in sys.argv else default


def direct_address(tools, vid):
    """A progressive MP4 address (format 18) for the direct-link case, found once."""
    yt = next(os.path.join(r, f) for r, _, fs in os.walk(os.path.join(tools, "yt-dlp")) for f in fs if f == "yt-dlp.exe")
    deno = next(os.path.join(r, f) for r, _, fs in os.walk(os.path.join(tools, "deno")) for f in fs if f == "deno.exe")
    p = subprocess.run([yt, "--ignore-config", "--no-warnings", "--js-runtimes", "deno:" + deno, "--extractor-args",
                        "youtube:player_client=default,web_embedded", "-f", "18", "--print", "urls", "--",
                        "https://www.youtube.com/watch?v=" + vid], capture_output=True, text=True, encoding="utf-8")
    return p.stdout.strip().splitlines()[-1]


def cost(exe, env, log, rows):
    """Plays a 720p video; GPU per process from Windows' GPU Engine counters, sampled every second."""
    seconds = 20
    p = subprocess.Popen([exe, "--hand-player-test", "--bench", "cost", VIDEOS[0], "--seconds", str(seconds)],
                         stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8", env=env)
    samples = []  # (time, gpu % summed over this process's engines)
    stop = threading.Event()

    def sample():
        while not stop.is_set():
            t = time.time()
            q = subprocess.run(["powershell", "-NoProfile", "-Command",
                                f"(Get-Counter '\\GPU Engine(pid_{p.pid}_*)\\Utilization Percentage' -ErrorAction SilentlyContinue).CounterSamples | Measure-Object -Property CookedValue -Sum | % Sum"],
                               capture_output=True, text=True)
            try:
                samples.append((t, float(q.stdout.strip() or 0)))
            except ValueError:
                pass
            time.sleep(max(0, 1 - (time.time() - t)))

    threading.Thread(target=sample, daemon=True).start()
    for line in p.stdout:
        if not line.startswith("{"):
            continue
        row = json.loads(line)
        end = time.time()
        inside = [g for t, g in samples if end - seconds + 2 <= t <= end]
        row["gpu_pct"] = round(statistics.mean(inside), 2) if inside else None
        row["bench"] = "cost"
        log.write(json.dumps(row) + "\n")
        log.flush()
        rows.append(row)
        print(f"  cost: {row}", flush=True)
    stop.set()
    p.wait()


def summary(rows):
    def stat(values):
        v = [x for x in values if x is not None]
        if not v:
            return "n/a"
        return f"{statistics.median(v):.0f} ({min(v):.0f}-{max(v):.0f}, n={len(v)})"

    for case in ["first", "listed", "again", "viewer", "direct"]:
        r = [x for x in rows if x.get("bench") == case]
        if not r:
            continue
        print(f"{case}: thumb {stat(x.get('thumb_ms') for x in r)} | search {stat(x.get('search_ms') for x in r)} | "
              f"metadata {stat(x.get('metadata_ms') for x in r)} | decoded {stat(x.get('decoded_ms') for x in r)} | "
              f"shown {stat(x.get('shown_ms') for x in r)} | second searches {sum(1 for x in r if (x.get('searches') or 1) > 1)} | "
              f"failures {sum(1 for x in r if x.get('failure'))}")


if __name__ == "__main__":
    main()
