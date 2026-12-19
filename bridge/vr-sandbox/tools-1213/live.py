"""Batch 1213 tools: live session helpers in the VR sandbox (run with miniconda's python, which has psutil).
live.py call '<json>'   one sandbox action in my turn
live.py press <name>    the app's sandbox press inlet (UDP 47632): an item's action ('Hide', 'Page(YouTube)', 'VideoDrop(0)'),
                        'type <words>', 'world <target>', or anything else to log every shown part
live.py cap <name>      both eyes to tools/live/<name>-left.png and -right.png (left also as a half-size jpg)
live.py log [n] [grep]  the last n lines of the app's vr-test.log (optionally only those containing grep)
"""
import json
import socket
import subprocess
import sys
from pathlib import Path

OWNER = "b1213/tools"
SANDBOX = r"C:\Users\Enzo\.orbiters-build\vr-sandbox\restorer\sandbox.py"
PY = r"C:\Users\Enzo\miniconda3\python.exe"
OUT = Path(r"C:\Users\Enzo\.orbiters-build\night-1119\batch-1213\tools\live")
LOGS = Path(r"C:\Users\Enzo\.orbiters-build\vr-sandbox\b1213-tools-r4\logs")


def call(args):
    r = subprocess.run([PY, SANDBOX, "call", "--owner", OWNER, json.dumps(args)], capture_output=True, text=True, timeout=120)
    return (r.stdout + r.stderr).strip()


def main():
    what = sys.argv[1]
    if what == "call":
        print(call(json.loads(sys.argv[2])))
    elif what == "press":
        name = " ".join(sys.argv[2:])
        socket.socket(socket.AF_INET, socket.SOCK_DGRAM).sendto(name.encode(), ("127.0.0.1", 47632))
        print("sent", name)
    elif what == "cap":
        OUT.mkdir(parents=True, exist_ok=True)
        print(call({"action": "capture", "output_prefix": str(OUT / sys.argv[2])}))
        try:
            from PIL import Image
            im = Image.open(OUT / f"{sys.argv[2]}-left.png").convert("RGB")
            im.resize((im.width // 2, im.height // 2)).save(OUT / f"{sys.argv[2]}-left.jpg", quality=85)
            print("jpg", OUT / f"{sys.argv[2]}-left.jpg")
        except Exception as e:  # noqa: BLE001
            print("no jpg:", e)
    elif what == "log":
        n = int(sys.argv[2]) if len(sys.argv) > 2 else 30
        grep = sys.argv[3] if len(sys.argv) > 3 else None
        lines = (LOGS / "vr-test.log").read_text(encoding="utf-8", errors="replace").splitlines()
        if grep:
            lines = [l for l in lines if grep in l]
        print("\n".join(l[:400] for l in lines[-n:]))
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
