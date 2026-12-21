#!/usr/bin/env python3
"""Moves the hand player's pinned programs (crates/orbiters-desktop/player-tools.json) to their publishers' newest
releases: yt-dlp's `yt-dlp_win.zip` (checked against the SHA2-256SUMS yt-dlp publishes with it) and Deno's
`deno-x86_64-pc-windows-msvc.zip` (checked against the `.sha256sum` Deno publishes beside it). Downloads each file once to
measure its size and SHA-256.

    python scripts/player_tools.py          # print what would change
    python scripts/player_tools.py --write  # write the Windows pin
    python scripts/player_tools.py --mac --write  # yt-dlp_macos and arm64 Deno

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
    mac = "--mac" in sys.argv
    path = PIN.with_name("player-tools-macos.json") if mac else PIN
    pin = json.loads(path.read_text(encoding="utf-8"))
    new = {}

    yt = latest("yt-dlp/yt-dlp")
    name = "yt-dlp_macos" if mac else "yt-dlp_win.zip"
    url = asset(yt, name)
    data = fetch(url)
    digest = hashlib.sha256(data).hexdigest()
    sums = fetch(asset(yt, "SHA2-256SUMS")).decode()
    if f"{digest}  {name}" not in sums:
        raise SystemExit(f"{name} does not match yt-dlp's published SHA2-256SUMS")
    new["yt_dlp"] = {"version": yt["tag_name"], "url": url, "bytes": len(data), "sha256": digest}

    deno = latest("denoland/deno")
    name = "deno-aarch64-apple-darwin.zip" if mac else "deno-x86_64-pc-windows-msvc.zip"
    url = asset(deno, name)
    data = fetch(url)
    digest = hashlib.sha256(data).hexdigest()
    # Deno's sum file is PowerShell's Get-FileHash output: "Hash      : <UPPER HEX>".
    if digest not in fetch(asset(deno, name + ".sha256sum")).decode("utf-8", "replace").lower():
        raise SystemExit(f"{name} does not match the .sha256sum Deno publishes")
    new["deno"] = {"version": deno["tag_name"].lstrip("v"), "url": url, "bytes": len(data), "sha256": digest}

    for key in new:
        was, now = pin.get(key, {}).get("version"), new[key]["version"]
        print(f"{key}: {was} -> {now}" if was != now else f"{key}: {now} (unchanged)")
    if "--write" in sys.argv:
        path.write_text(json.dumps(new, indent=2) + "\n", encoding="utf-8")
        print(f"written: {path}")


if __name__ == "__main__":
    main()
