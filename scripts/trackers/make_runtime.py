#!/usr/bin/env python3
"""Makes the small Java that SlimeVR's server runs on, packed as N4N0 downloads it. Nothing is uploaded.

    python3 scripts/trackers/make_runtime.py --jdk <JDK> --jmods <jmods> --platform macos-aarch64 --out <folder>

<JDK>: a Temurin 25 for this computer (its `Contents/Home` on a Mac), whose jlink is run. <jmods>: Temurin's `jmods` package of the very
same version, for the platform the runtime is for: a Mac makes Windows' too (`--platform windows-x86_64`). Both are on
https://github.com/adoptium/temurin25-binaries/releases. Prints the runtime's lines of crates/orbiters-slimevr/parts.json.

- The programs in it keep Temurin's own signatures (on a Mac the Eclipse Foundation's Developer ID, notarized): no program is stripped or
  changed, or macOS would not run them. This is checked for a Mac's.
- Temurin is GPLv2 with the Classpath Exception: `legal/` stays in the package, and `SOURCE.txt` says where its source is.
- The same input gives the same file: times, owners and order are fixed.
"""
import argparse
import gzip
import hashlib
import json
import pathlib
import subprocess
import sys
import tarfile
import tempfile

# What the server of `MADE_FOR` needs (jdeps, and what it asks for while it runs).
MODULES = """java.base java.datatransfer java.xml java.prefs java.desktop java.logging java.management java.security.sasl java.naming
java.net.http java.rmi java.security.jgss jdk.crypto.ec jdk.jfr jdk.security.auth jdk.unsupported""".split()
PLATFORMS = {"macos-aarch64": "bin/java", "windows-x86_64": "bin/java.exe"}
ADDRESS = "https://github.com/Orbiters-cc/Orbiters-N4N0/releases/download/trackers/"


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--jdk", type=pathlib.Path, required=True)
    p.add_argument("--jmods", type=pathlib.Path, required=True)
    p.add_argument("--platform", choices=PLATFORMS, required=True)
    p.add_argument("--out", type=pathlib.Path, required=True)
    a = p.parse_args()
    jlink = a.jdk / "bin/jlink"
    version = dict(l.split("=", 1) for l in (a.jdk / "release").read_text().splitlines() if "=" in l)
    named = version["JAVA_RUNTIME_VERSION"].strip('"').removesuffix("-LTS")
    folder = f"java-{named}-{a.platform}".replace("+", "_")
    a.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as work:
        made = pathlib.Path(work) / folder
        subprocess.run([jlink, "--module-path", a.jmods, "--add-modules", ",".join(MODULES), "--strip-java-debug-attributes", "--no-header-files", "--no-man-pages", "--output", made], check=True)
        java = made / PLATFORMS[a.platform]
        if not java.is_file():
            sys.exit(f"no {PLATFORMS[a.platform]}: are the jmods {a.platform}'s?")
        (made / "SOURCE.txt").write_text(
            f"Eclipse Temurin {named}, made smaller with its own jlink; nothing in it is changed.\n"
            "GNU General Public License, version 2, with the Classpath Exception: see legal/.\n"
            f"Its source: https://github.com/adoptium/temurin25-binaries/releases/tag/jdk-{named.replace('+', '%2B')} (OpenJDK25U-sources)\n"
        )
        if a.platform.startswith("macos"):
            for f in [java, *made.rglob("*.dylib")]:
                subprocess.run(["codesign", "--verify", "--strict", f], check=True)
        packed = a.out / f"{folder}.tar.gz"
        pack(made, packed)
    data = packed.read_bytes()
    line = {"url": ADDRESS + packed.name, "size": len(data), "sha256": hashlib.sha256(data).hexdigest(), "folder": folder}
    print(json.dumps({a.platform: line}, indent=2))
    print(packed)


def pack(folder, to):
    def plain(info):
        info.uid = info.gid = info.mtime = 0
        info.uname = info.gname = ""
        info.mode = 0o755 if info.isdir() or info.mode & 0o100 else 0o644
        return info

    with open(to, "wb") as raw, gzip.GzipFile(filename="", fileobj=raw, mode="wb", compresslevel=9, mtime=0) as zipped, tarfile.open(fileobj=zipped, mode="w") as tar:
        for f in [folder, *sorted(folder.rglob("*"))]:
            # (A link inside, as Temurin's `legal` has them for texts that are the same.)
            tar.add(f, arcname=str(f.relative_to(folder.parent)), recursive=False, filter=plain)


if __name__ == "__main__":
    main()
