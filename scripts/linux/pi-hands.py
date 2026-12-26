"""The mouse and the keys of pi-desk.sh's desktop, over wayvnc's socket (RFB 3.8, no password: the socket is the user's own).
pi-hands.py <socket> 'click X Y' 'rclick X Y' 'double X Y' 'move X Y' 'drag X Y X2 Y2' 'wheel X Y NOTCHES' 'key [Ctrl+]Name' 'type TEXT' 'wait SECONDS'..."""
import socket
import struct
import sys
import time

KEYS = {"Escape": 0xFF1B, "Return": 0xFF0D, "Tab": 0xFF09, "BackSpace": 0xFF08, "Delete": 0xFFFF, "Up": 0xFF52, "Down": 0xFF54, "Left": 0xFF51,
        "Right": 0xFF53, "Home": 0xFF50, "End": 0xFF57, "Ctrl": 0xFFE3, "Shift": 0xFFE1, "Alt": 0xFFE9, "Super": 0xFFEB, "F4": 0xFFC1, "F5": 0xFFC2}


class Hands:
    def __init__(self, path):
        self.s = socket.socket(socket.AF_UNIX)
        self.s.connect(path)
        self.read(12)
        self.s.sendall(b"RFB 003.008\n")
        kinds = self.read(self.read(1)[0])
        assert 1 in kinds, f"a password is asked: {list(kinds)}"
        self.s.sendall(b"\x01")
        assert self.read(4) == b"\0\0\0\0"
        self.s.sendall(b"\x01")
        size = self.read(24)
        self.read(struct.unpack(">I", size[20:])[0])
        self.at = (0, 0)

    def read(self, n):
        out = b""
        while len(out) < n:
            got = self.s.recv(n - len(out))
            assert got, "the desktop closed"
            out += got
        return out

    def mouse(self, x, y, buttons=0):
        self.at = (x, y)
        self.s.sendall(struct.pack(">BBHH", 5, buttons, x, y))
        time.sleep(0.03)

    def press(self, x, y, button=1):
        self.mouse(x, y)
        time.sleep(0.15)
        self.mouse(x, y, button)
        time.sleep(0.08)
        self.mouse(x, y)

    def key(self, sym, down):
        self.s.sendall(struct.pack(">BBxxI", 4, down, sym))
        time.sleep(0.02)

    def do(self, line):
        what, _, rest = line.partition(" ")
        if what == "type":
            for c in rest:
                sym = ord(c) if ord(c) < 0x100 else 0x01000000 + ord(c)
                self.key(sym, 1)
                self.key(sym, 0)
            return
        if what == "key":
            syms = [KEYS.get(k) or ord(k) for k in rest.split("+")]
            for s in syms:
                self.key(s, 1)
            for s in reversed(syms):
                self.key(s, 0)
            return
        if what == "wait":
            time.sleep(float(rest))
            return
        n = [int(v) for v in rest.split()]
        if what == "click":
            self.press(*n)
        elif what == "rclick":
            self.press(*n, button=4)
        elif what == "double":
            self.press(*n)
            for down in (1, 0):  # at a hand's pace: 0.12 s after the first
                time.sleep(0.06)
                self.mouse(*n, down)
        elif what == "move":
            self.mouse(*n)
        elif what == "drag":
            self.mouse(n[0], n[1])
            time.sleep(0.15)
            self.mouse(n[0], n[1], 1)
            for i in range(1, 21):
                self.mouse(n[0] + (n[2] - n[0]) * i // 20, n[1] + (n[3] - n[1]) * i // 20, 1)
            time.sleep(0.1)
            self.mouse(n[2], n[3])
        elif what == "wheel":
            self.mouse(n[0], n[1])
            for _ in range(abs(n[2])):
                self.mouse(n[0], n[1], 16 if n[2] < 0 else 8)
                self.mouse(n[0], n[1])
        else:
            raise SystemExit(f"unknown: {line}")


hands = Hands(sys.argv[1])
for line in sys.argv[2:]:
    hands.do(line)
time.sleep(0.1)
