#!/usr/bin/env python3
"""Writes the add-on's notices file (THIRD-PARTY.txt, the `notices` file of every package): the license text of every crate built into
`orbiters-bridge` for Windows, with the public repository's own generator (`scripts/third_party_licenses.py`, its rules and texts),
over this workspace instead of the public one.

    python bridge/scripts/third_party.py <out file>     # from the public checkout's root; after Cargo.lock changes
"""

import importlib.util
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
BRIDGE = os.path.dirname(HERE)
ROOT = os.path.dirname(BRIDGE)

spec = importlib.util.spec_from_file_location("public_licenses", os.path.join(ROOT, "scripts", "third_party_licenses.py"))
public = importlib.util.module_from_spec(spec)
spec.loader.exec_module(public)


def main():
    out = os.path.abspath(sys.argv[1]) if len(sys.argv) > 1 else os.path.join(BRIDGE, "THIRD-PARTY.txt")
    public.SHIPPED = ["orbiters-bridge"]
    # Nothing of the public programs' own: no fonts, templates or native libraries are in this program.
    public.VENDORED = []
    public.NATIVE = []
    public.OUTPUT = out
    os.chdir(BRIDGE)
    real_chdir = os.chdir
    # The generator goes to the public root first: it is kept here, where `cargo metadata` reads this workspace.
    os.chdir = lambda _path: None
    try:
        public.main()
    finally:
        os.chdir = real_chdir
    with open(out, encoding="utf-8") as f:
        text = f.read()
    text = text.replace(
        "The license texts of the components built into Orbiters - N4N0's programs (`orbiters-desktop`, `orbiters-capture`, "
        "`orbiters-reconstruct`, `orbiters-voice`, `orbiters-call`) and of the native libraries next to them. Ship this file with "
        "the programs. See `THIRD_PARTY_NOTICES.md` for an overview, the fonts and the models.",
        "The license texts of the components built into the VRChat bridge add-on of Orbiters - N4N0 (`orbiters-bridge.exe`). "
        "It ships with the program.")
    with open(out, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)


if __name__ == "__main__":
    main()
