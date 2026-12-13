#!/usr/bin/env python3
"""Moves the hand player's pinned programs (crates/orbiters-desktop/player-tools.json) to their publishers' newest
releases: yt-dlp's `yt-dlp_win.zip` (checked against the SHA2-256SUMS yt-dlp publishes with it) and QuickJS-ng's
`qjs-windows-x86_64.exe`. Downloads each file once to measure its size and SHA-256.

    python scripts/player_tools.py          # print what would change
    python scripts/player_tools.py --write  # write the new pin

Run it when YouTube videos stop resolving (yt-dlp follows YouTube's changes within days) and before a release.
"""
import hashlib
import json
import pathlib
import sys
import urllib.request

PIN = pathlib.Path(__file__).resolve().parent.parent / "crates" / "orbiters-desktop" / "player-tools.json"


def latest(repo):
    with urllib.request.urlopen(f"https://api.github.com/repos/{repo}/releases/latest", timeout=30) as r:
        return json.load(r)


def fetch(url):
    with urllib.request.urlopen(url, timeout=120) as r:
        return r.read()


def asset(release, name):
    for a in release["assets"]:
        if a["name"] == name:
            return a["browser_download_url"]
    raise SystemExit(f"{name} is not in {release['tag_name']}")


def main():
    pin = json.loads(PIN.read_text(encoding="utf-8"))
    new = {}

    yt = latest("yt-dlp/yt-dlp")
    url = asset(yt, "yt-dlp_win.zip")
    data = fetch(url)
    digest = hashlib.sha256(data).hexdigest()
    sums = fetch(asset(yt, "SHA2-256SUMS")).decode()
    if f"{digest}  yt-dlp_win.zip" not in sums:
        raise SystemExit("yt-dlp_win.zip does not match yt-dlp's published SHA2-256SUMS")
    new["yt_dlp"] = {"version": yt["tag_name"], "url": url, "bytes": len(data), "sha256": digest}

    qjs = latest("quickjs-ng/quickjs")
    url = asset(qjs, "qjs-windows-x86_64.exe")
    data = fetch(url)
    new["quickjs"] = {"version": qjs["tag_name"].lstrip("v"), "url": url, "bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}

    for key in new:
        was, now = pin.get(key, {}).get("version"), new[key]["version"]
        print(f"{key}: {was} -> {now}" if was != now else f"{key}: {now} (unchanged)")
    if "--write" in sys.argv:
        PIN.write_text(json.dumps(new, indent=2) + "\n", encoding="utf-8")
        print(f"written: {PIN}")


if __name__ == "__main__":
    main()
