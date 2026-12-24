"""Run one project sync test binary in an isolated temporary root.

Pass the executable printed by cargo test -p orbiters-project-sync --lib --no-run.
With no case, run the focused suite. Large cases run one at a time.
"""
import argparse
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile


def interrupted(signum, frame):
    raise SystemExit(128 + signum)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("case", nargs="?", choices=["maximum_project", "hundred_thousand", "large_loopback", "ten_quiet_projects", "random"])
    args = parser.parse_args()
    if args.case == "ten_quiet_projects" and sys.platform != "darwin":
        parser.error("The idle sampler needs macOS")
    command = [str(args.binary.resolve(strict=True)), "--nocapture"]
    if args.case:
        name = "review::second::random::random" if args.case == "random" else "tests::" + args.case
        command.extend(["--ignored", "--exact", name])
    signal.signal(signal.SIGTERM, interrupted)
    if hasattr(signal, "SIGHUP"):
        signal.signal(signal.SIGHUP, interrupted)
    with tempfile.TemporaryDirectory(prefix="project-check-") as root:
        available = shutil.disk_usage(root).free
        print(f"Before test: {available / (1 << 30):.2f} GiB free", flush=True)
        if available < 8 << 30:
            parser.error("Less than 8 GiB available")
        env = dict(os.environ, TMPDIR=root, TEMP=root, TMP=root)
        # subprocess.run kills and waits for this child if the parent is
        # interrupted. Only then does TemporaryDirectory remove its files.
        result = subprocess.run(command, env=env)
        if sys.platform == "darwin":
            import resource
            stats = resource.getrusage(resource.RUSAGE_CHILDREN)
            print(f"Maximum resident size {stats.ru_maxrss} bytes")
        return result.returncode


if __name__ == "__main__":
    sys.exit(main())
