#!/usr/bin/env python3
"""Takes from SlimeVR's generated Rust the messages crates/orbiters-slimevr speaks, and leaves out the others.

    python3 vendor/solarxr-protocol/cut.py <SolarXR-Protocol>        (its folder at the commit the new server names)

Writes `src` of this folder anew. Run it again when orbiters-slimevr uses another message, or for another version of the server; what to
change beside it is in ORBITERS.md. The numbers of all messages stay, so one that is left out is still told apart, and passed over.
"""
import pathlib
import re
import shutil
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
OURS = HERE.parent.parent / "crates/orbiters-slimevr/src"
UNIONS = ["RpcMessage", "DriverMessage", "DataFeedMessage"]


def snake(name):
    name = re.sub(r"([A-Z]+)([A-Z][a-z])", r"\1_\2", name)
    return re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", name).lower()


def cut_union(text, union, used):
    """Leaves out all of a header's ways to a message that is not used: its reader, its check, its line for people."""
    for name in set(re.findall(rf"{union}::(\w+) => v\.verify", text)):
        reader = re.search(rf"  pub fn (message_as_\w+)\(&self\) -> Option<{name}<'a>>", text)
        if not reader:
            sys.exit(f"{union}::{name}: no reader, the generated code has another shape now")
        if f"{union}::{name}" in used or re.search(rf"\b{reader[1]}\b", used):
            continue
        parts = [
            rf"  #\[inline\]\n  #\[allow\(non_snake_case\)\]\n  pub fn {reader[1]}\(.*?\n  \}}\n\n",
            rf" *{union}::{name} => v\.verify[^\n]*\n",
            rf"        {union}::{name} => \{{\n.*?\n        \}},\n",
        ]
        for part in parts:
            text, count = re.subn(part, "", text, flags=re.S)
            if count != 1:
                sys.exit(f"{union}::{name}: found {count} times, the generated code has another shape now: {part}")
    return text


def main():
    theirs = pathlib.Path(sys.argv[1]).resolve() / "protocol/rust/src"
    used = "\n".join(p.read_text() for p in sorted(OURS.rglob("*.rs")))
    files = {p.relative_to(theirs): p.read_text() for p in sorted(theirs.rglob("*.rs"))}
    parts = {p: t for p, t in files.items() if p.name.endswith("_generated.rs")}
    for union in UNIONS:
        header = next(p for p in parts if p.name == snake(union) + "_header_generated.rs")
        parts[header] = cut_union(parts[header], union, used)

    # What each file defines, and from what is used here on: every file that a kept one names something of.
    # (An enum names its values, which are called as the messages are, but needs none of them.)
    enum = re.compile(r"^pub struct \w+\(pub \w+\);", re.M)
    words = {p: set() if enum.search(t) else set(re.findall(r"\w+", re.sub(r"//.*", "", t))) for p, t in parts.items()}
    defines = {p: set(re.findall(r"^pub (?:struct|enum) (\w+)", t, re.M)) for p, t in parts.items()}
    kept, wanted = set(), set(re.findall(r"\w+", used))
    while new := {p for p in parts if p not in kept and defines[p] & wanted}:
        kept |= new
        wanted |= set().union(*(words[p] for p in new))

    root = files[pathlib.Path("generated/mod.rs")]
    for p in set(parts) - kept:
        root, count = re.subn(rf"^ *mod {p.stem};\n *pub use self::{p.stem}::\*;\n", "", root, flags=re.M)
        if count != 1:
            sys.exit(f"{p}: named {count} times in mod.rs")
    while (less := re.sub(r"^( *)pub mod (\w+) \{\n *use super::\*;\n\1\} // \2\n", "", root, flags=re.M)) != root:
        root = less

    shutil.rmtree(HERE / "src")
    for p in kept | (set(files) - set(parts)):
        (HERE / "src" / p).parent.mkdir(parents=True, exist_ok=True)
        (HERE / "src" / p).write_text(root if p == pathlib.Path("generated/mod.rs") else parts.get(p, files[p]))
    commit = subprocess.run(["git", "-C", str(theirs), "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
    print(f"{len(kept)} of {len(parts)} files, from commit {commit or 'unknown'}: ORBITERS.md has to name it")


main()
