#!/usr/bin/env python3
"""Updates the installed Orbiters - N4N0 on this Mac without a person: python3 tools/mac-update/update.py [version]

The app does the work itself. It looks for updates, downloads and checks them; an update that waits is installed as the app starts
(`controller/update.rs`, `pending_setup`), signature and SHA-256 included. This only asks the app to quit, as `--quit` does, and
opens it again, when nobody uses the computer and nothing is under way. It never kills the app and never touches its files.

  --check     only says what is installed, what waits and what would hold it up; changes nothing
  --wait M    minutes to wait for a quiet moment (default 0: says why not, and ends)
  --idle S    seconds without mouse or keyboard before it starts (default 300)

Ends with 0: up to date or updated. 2: not now (someone is there, a game, a call, ...). 1: something went wrong; the app is opened again.
"""
import argparse, json, pathlib, plistlib, re, subprocess, sys, time

APP = pathlib.Path("/Applications/Orbiters - N4N0.app")
PROGRAM = APP / "Contents/MacOS/orbiters-desktop"
READY = pathlib.Path.home() / "Library/Application Support/Orbiters/Desktop/updates/ready.json"


def out(*args):
    return subprocess.run(args, capture_output=True, text=True).stdout


def number(version):
    """0.3.18-nightly.31 -> (0, 3, 18, 0, 31); a stable release is newer than its nightlies."""
    m = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)(?:-(?:nightly|dev)\.(\d+))?", version)
    if not m:
        sys.exit(f"not a version: {version}")
    a, b, c, n = m.groups()
    return (int(a), int(b), int(c), 1 if n is None else 0, int(n or 0))


def installed():
    info = plistlib.loads((APP / "Contents/Info.plist").read_bytes())
    short, build = info["CFBundleShortVersionString"], info["CFBundleVersion"]
    parts = build.split(".")
    return short if "-" in short or len(parts) < 4 else f"{'.'.join(parts[:3])}-nightly.{parts[3]}"


def waiting():
    """The version downloaded and not started yet, or None."""
    try:
        ready = json.loads(READY.read_text())
    except (OSError, ValueError):
        return None
    if ready.get("started") or ready.get("blocked") or number(ready["version"]) <= number(installed()):
        return None
    return ready["version"]


def processes():
    """(pid, command) of the installed app's own processes; a test build elsewhere is not one."""
    rows = (line.strip().split(None, 1) for line in out("/bin/ps", "-axo", "pid=,command=").splitlines())
    return [(int(r[0]), r[1]) for r in rows if len(r) == 2 and r[1].startswith(str(APP / "Contents/MacOS") + "/")]


def service():
    return next((pid for pid, c in processes() if c == str(PROGRAM) or c.startswith(f"{PROGRAM} --hidden") or c.startswith(f"{PROGRAM} --page")), None)


def window():
    return any(c.startswith(f"{PROGRAM} --window") for _, c in processes())


def sends(pid):
    """Bytes a second the app sends over the network (an upload); what it tells its own window stays on this computer."""
    seen = {}
    for line in out("/usr/bin/nettop", "-n", "-L", "2", "-s", "3", "-x", "-J", "bytes_out", "-p", str(pid)).splitlines():
        name, _, rest = line.partition(",")
        if "<->" in name and not re.search(r"<->(127\.|::1[.:%])", name):
            seen.setdefault(name, []).append(int(rest.strip(",") or 0))
    return sum(max(0, v[-1] - v[0]) for v in seen.values()) / 3


def hindrance(idle):
    m = re.search(r'"HIDIdleTime" = (\d+)', out("/usr/sbin/ioreg", "-r", "-c", "IOHIDSystem", "-d", "1"))
    if not m:
        return "cannot tell whether someone uses the computer"
    if int(m[1]) / 1e9 < idle:
        return f"someone used the computer {int(int(m[1]) / 1e9)} s ago"
    if re.search(r"VRChat\.exe|start_protected_game", out("/bin/ps", "-axo", "command=")):
        return "VRChat runs"
    for _, c in processes():
        for name, what in (("orbiters-call", "a call"), ("orbiters-reconstruct", "a reconstruction"), ("orbiters-voice", "the voice")):
            if c.startswith(str(APP / "Contents/MacOS" / name)):
                return f"{what} is under way"
    pid = service()
    if pid and sends(pid) > 100_000:
        return "the app sends something"
    return None


def start(hidden):
    # Right after a quit macOS can refuse the start ("error -600"): the app would stay closed.
    for left in range(9, -1, -1):
        if subprocess.run(["/usr/bin/open", "-g", str(APP), *(["--args", "--hidden"] if hidden else [])]).returncode == 0:
            return
        if left:
            time.sleep(1)
    sys.exit("the app was quit and macOS does not start it: start it by hand")


def restart():
    pid, hidden = service(), not window()
    if pid:
        subprocess.run([str(PROGRAM), "--quit"], check=True)
        end = time.time() + 120
        while any(p == pid for p, _ in processes()):
            if time.time() > end:
                sys.exit("the app did not quit within 2 minutes; it was left alone")
            time.sleep(0.3)
    start(hidden)


def until(what, seconds):
    end = time.time() + seconds
    while time.time() < end:
        if what():
            return True
        time.sleep(1)
    return False


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("version", nargs="?")
    ask.add_argument("--check", action="store_true")
    ask.add_argument("--wait", type=float, default=0)
    ask.add_argument("--idle", type=float, default=300)
    a = ask.parse_args()
    before = installed()
    if a.check:
        print(f"installed {before}; waiting {waiting() or 'none'}; runs {bool(service())}, window {window()}; held up by: {hindrance(a.idle) or 'nothing'}")
        return 0
    wanted = number(a.version) if a.version else None
    if wanted and number(before) >= wanted or not wanted and not waiting():
        print(f"{before} is installed, nothing newer waits")
        return 0
    end = time.time() + a.wait * 60
    while why := hindrance(a.idle):
        if time.time() >= end:
            print(f"not now: {why}")
            return 2
        time.sleep(15)
    aim = lambda: number(installed()) >= (wanted or number(before)) and installed() != before and service() is not None
    # Not downloaded yet: a start looks after 5 s and downloads, and the next one installs.
    if not waiting():
        restart()
        if not until(waiting, 180):
            print(f"no update was downloaded; {installed()} stays")
            return 1
        time.sleep(3)
        if why := hindrance(min(a.idle, 60)):
            print(f"downloaded, not installed now: {why}")
            return 2
    restart()
    done = until(aim, 180)
    if service() is None:
        start(True)
    whole = subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", str(APP)]).returncode == 0
    print(f"{before} -> {installed()}, signature {'whole' if whole else 'BROKEN'}, runs {service() is not None}")
    return 0 if done and whole else 1


if __name__ == "__main__":
    sys.exit(main())
