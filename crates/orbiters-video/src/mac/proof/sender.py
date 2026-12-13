import array
import mmap
import os
import socket
import struct
import sys
import tempfile
import time

root = sys.argv[1]
pid = os.getpid()
server = socket.socket(socket.AF_UNIX)
server.bind(os.path.join(root, f"{pid}.sock"))
server.listen()
server.settimeout(8)
print("ready", flush=True)


def send(width, height, token, bgra, action):
    client, _ = server.accept()
    with client, tempfile.TemporaryFile(dir=root) as backing:
        client.settimeout(6)
        stride = width * 4 + 64
        slot = stride * height
        size = 16384 + 4 * slot
        backing.truncate(size)
        with mmap.mmap(backing.fileno(), size) as memory:
            struct.pack_into("<8I2Q", memory, 0, 0x4654504e, 1, token, width, height, 87, stride, 4, 16384, slot)
            memory[16384:16384 + slot] = bytes(bgra) * (slot // 4)
            struct.pack_into("<Q", memory, 80, 1)
            struct.pack_into("<Q", memory, 48, 256)
            hello = struct.pack("<4I", 1, 8, 1, pid)
            texture = struct.pack("<10IQ", 2, 40, token, 1, width, height, 87, stride, 4, 0, size)
            client.sendmsg([hello, texture], [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", [backing.fileno()]))])
            if action == "replace":
                time.sleep(0.65)
                struct.pack_into("<I", memory, 72, 1)
                client.sendall(struct.pack("<3I", 3, 4, token))
            assert client.recv(1) == b""


send(640, 360, 10, [0, 0, 245, 255], "discover")
send(640, 360, 10, [0, 0, 245, 255], "replace")
time.sleep(0.15)
send(360, 640, 11, [0, 245, 0, 255], "finish")
print("disconnected", flush=True)
