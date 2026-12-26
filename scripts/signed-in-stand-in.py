"""A made-up Orbiters server and a made-up VRChat in one program, on this computer's loopback only, for the memory bench of the
signed-in app (`scripts/signed-in-bench.py`).

    python scripts/signed-in-stand-in.py [--port 0] [--friends 300] [--groups 6] [--log <file>]

It prints `PORT <n>` once it listens. A sandboxed app is pointed at it with `ORBITERS_SANDBOX_API=http://127.0.0.1:<n>/` (Orbiters)
and `ORBITERS_SANDBOX_VRCHAT=http://127.0.0.1:<n>/` (VRChat: its host is the path's first part, `/api.vrchat.cloud/api/1/…`). Every
person, group, world and picture is made up. Anything it does not know is answered 404 and written to the log with `?`.
"""

import argparse
import base64
import hashlib
import json
import re
import socketserver
import struct
import threading
import time
import zlib
from http.server import BaseHTTPRequestHandler
from urllib.parse import parse_qs, urlsplit

ME = "usr_aaaaaaaa-0000-4000-8000-000000000000"
API = "https://api.vrchat.cloud/api/1"
NOW = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime())


def friend_id(n):
    return f"usr_{n:08x}-0000-4000-8000-{n:012x}"


def world_id(n):
    return f"wrld_{n:08x}-0000-4000-8000-{n:012x}"


def group_id(n):
    return f"grp_{n:08x}-0000-4000-8000-{n:012x}"


def picture_url(kind, n, size=256):
    return f"{API}/image/file_{kind:02x}{n:06x}-0000-4000-8000-{n:012x}/1/{size}"


_pictures = {}
_pictures_lock = threading.Lock()


def picture(path):
    """A picture of its own for each address, of the size asked (VRChat's thumbnails are PNG)."""
    with _pictures_lock:
        if path in _pictures:
            return _pictures[path]
    seed = hashlib.sha256(path.encode()).digest()
    size = int(path.rsplit("/", 1)[-1]) if path.rsplit("/", 1)[-1].isdigit() else 512
    size = min(size, 1024)
    made = png(size, size if size <= 256 else size * 3 // 4, seed)
    with _pictures_lock:
        _pictures[path] = made
    return made


def png(width, height, seed):
    """A smooth picture of its own for each seed, written here: the bench needs no picture library."""
    row = bytearray(width * 3)
    for c in range(3):
        a, b = seed[c], seed[c + 3]
        row[c::3] = bytes((a + (b - a) * x // width) % 256 for x in range(width))
    # Eight bands, each a little darker: rows of one band are the same bytes.
    bands = [b"\0" + bytes(v * (12 - k) // 12 for v in row) for k in range(8)]
    raw = b"".join(bands[k] * (height * (k + 1) // 8 - height * k // 8) for k in range(8))
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 1)) + chunk(b"IEND", b"")


class World:
    def __init__(self, friends, groups):
        self.friends, self.groups = friends, groups

    def online(self, n):
        # A fifth in the game, a twentieth on the website.
        return "online" if n % 5 == 0 else "active" if n % 20 == 1 else "offline"

    def friend(self, n):
        state = self.online(n)
        place = f"{world_id(n % 30)}:{10000 + n}~region(eu)" if n % 10 == 0 else "private"
        return {
            "id": friend_id(n), "displayName": f"Invented Person {n}", "bio": "Made up for a measurement.", "bioLinks": [],
            "iconUrl": picture_url(1, n), "currentAvatarImageUrl": picture_url(2, n, 512), "currentAvatarThumbnailImageUrl": picture_url(2, n),
            "userIcon": "", "profilePicOverride": "", "status": ["active", "join me", "ask me", "busy"][n % 4], "statusDescription": f"status {n}",
            "tags": ["system_trust_known", "language_eng"], "developerType": "none", "platform": "standalonewindows" if state == "online" else "web" if state == "active" else "offline",
            "last_platform": "standalonewindows", "last_login": NOW, "last_activity": NOW, "isFriend": True, "friendKey": "",
            "location": place if state == "online" else "offline", "state": state,
        }

    def me(self):
        by = {"online": [], "active": [], "offline": []}
        for n in range(self.friends):
            by[self.online(n)].append(friend_id(n))
        return {
            "id": ME, "displayName": "Measured Member", "username": "measured", "iconUrl": picture_url(3, 0), "userIcon": "",
            "currentAvatar": "avtr_00000000-0000-4000-8000-000000000001", "currentAvatarImageUrl": picture_url(3, 1, 512),
            "currentAvatarThumbnailImageUrl": picture_url(3, 1), "tags": ["system_trust_known"], "status": "active", "statusDescription": "",
            "friends": by["online"] + by["active"] + by["offline"], "onlineFriends": by["online"], "activeFriends": by["active"], "offlineFriends": by["offline"],
            "twoFactorAuthEnabled": True, "emailVerified": True, "state": "offline", "last_login": NOW, "bio": "", "bioLinks": [], "presence": {},
        }

    def world(self, n):
        return {
            "id": world_id(n), "name": f"Made-up World {n}", "description": "A lake, a cabin, a fire.", "authorId": friend_id(n), "authorName": f"Invented Person {n}",
            "capacity": 32, "recommendedCapacity": 16, "imageUrl": picture_url(4, n, 1024), "thumbnailImageUrl": picture_url(4, n), "releaseStatus": "public",
            "tags": ["system_approved"], "favorites": 100 + n, "visits": 5000 + n, "heat": 3, "popularity": 4, "occupants": n % 40, "publicOccupants": n % 40, "privateOccupants": 0,
            "instances": [[f"{10000 + i}~region(eu)", 5 + i] for i in range(3)], "created_at": NOW, "updated_at": NOW, "publicationDate": NOW, "labsPublicationDate": NOW,
            "unityPackages": [{"platform": "standalonewindows", "unityVersion": "2022.3.22f1"}], "version": 3, "organization": "vrchat",
        }

    def group(self, n, member=True):
        g = {
            "id": group_id(n), "name": f"Made-up Group {n}", "shortCode": f"MADE{n}", "discriminator": "0001", "description": "Nobody is in it.", "rules": "Be kind.",
            "links": [], "languages": ["eng"], "iconUrl": picture_url(5, n), "iconId": None, "bannerUrl": picture_url(6, n, 1024), "bannerId": None, "memberCount": 120 + n,
            "onlineMemberCount": 7, "ownerId": ME if n == 0 else friend_id(n), "privacy": "default", "joinState": "open", "tags": [], "isVerified": False, "createdAt": NOW,
            "membershipStatus": "member", "roles": [],
        }
        if member:
            g["myMember"] = {"id": f"gmem_{n:08x}-0000-4000-8000-{n:012x}", "groupId": group_id(n), "userId": ME, "roleIds": [], "mRoleIds": [], "permissions": ["*"] if n == 0 else [],
                             "membershipStatus": "member", "joinedAt": NOW}
        return g

    def vrchat(self, path, q):
        offset, most = int(q.get("offset", ["0"])[0]), int(q.get("n", ["100"])[0])
        page = lambda items: items[offset:offset + most]
        if path == "/auth":
            return {"ok": True, "token": "authcookie_made-up"}
        if path == "/auth/user":
            return self.me()
        if path == "/auth/user/friends":
            off = q.get("offline", ["false"])[0] == "true"
            return page([self.friend(n) for n in range(self.friends) if (self.online(n) == "offline") == off])
        if path == "/favorite/groups":
            kind = q.get("type", ["friend"])[0]
            return [{"id": f"fvgrp_{i:08x}-0000-4000-8000-{i:012x}", "ownerId": ME, "name": f"group_{i}", "displayName": f"Favourites {i}", "type": kind, "visibility": "private", "tags": []} for i in range(3)]
        if path == "/favorites":
            kind = q.get("type", ["friend"])[0]
            of = {"friend": friend_id, "world": world_id, "avatar": lambda n: f"avtr_{n:08x}-0000-4000-8000-{n:012x}"}[kind]
            return page([{"id": f"fvrt_{n:08x}-0000-4000-8000-{n:012x}", "type": kind, "favoriteId": of(n), "tags": [f"group_{n % 3}"]} for n in range(60)])
        if path == "/auth/user/notifications" or path == "/notifications":
            return []
        if path == "/auth/user/favoritelimits":
            return {"maxFavoriteGroups": {"avatar": 6, "friend": 4, "world": 4}, "maxFavoritesPerGroup": {"avatar": 50, "friend": 150, "world": 100}}
        if path in ("/worlds", "/worlds/active", "/worlds/favorites", "/worlds/recent"):
            return page([self.world(n) for n in range(100)])
        if path == "/inventory":
            return {"data": [], "totalCount": 0}
        if path in ("/files", "/avatars", "/avatars/favorites"):
            return []
        if path.startswith("/calendar"):
            return {"results": [], "totalCount": 0, "hasNext": False}
        m = re.fullmatch(r"/users/usr_a{8}[^/]*/groups/permissions", path)
        if m:
            return {group_id(n): ["*"] if n == 0 else [] for n in range(self.groups)}
        if re.fullmatch(r"/users/[^/]+/groups", path):
            return [{**self.group(n, False), "groupId": group_id(n), "id": f"gmem_{n:08x}-0000-4000-8000-{n:012x}"} for n in range(self.groups)]
        m = re.fullmatch(r"/users/[^/]+/mutuals", path)
        if m:
            return {"friends": 3, "groups": 1}
        m = re.fullmatch(r"/(users|profile)/usr_([0-9a-f]{8})-[^/]+", path)
        if m:
            return self.me() if m[2] == "aaaaaaaa" else {**self.friend(int(m[2], 16)), "note": "", "date_joined": "2021-04-01", "badges": []}
        m = re.fullmatch(r"/worlds/wrld_([0-9a-f]{8})-[^/]+", path)
        if m:
            return self.world(int(m[1], 16))
        m = re.fullmatch(r"/groups/grp_([0-9a-f]{8})-[^/]+", path)
        if m:
            return self.group(int(m[1], 16))
        if re.fullmatch(r"/groups/[^/]+/(roles|members|posts|announcement|instances)", path):
            return []
        return None

    def orbiters(self, path, q):
        names = "n4n0-vrchat-login n4n0-calls n4n0-assistant-actions n4n0-devices n4n0-messages".split()
        if path == "/unity-wizard/token":
            return {"token": "", "user": "9000001", "username": "Measured Member", "avatarUrl": None, "features": {n: n != "n4n0-calls" for n in names}}
        if path == "/features/mine":
            return {"features": {n: n != "n4n0-calls" for n in q.get("names", [""])[0].split(",") if n}}
        if path == "/n4n0/language":
            return {"preferredLanguage": "en"}
        if path == "/n4n0/messages":
            return {"open": True, "text_max": 1000, "keep_days": 30, "reachable_days": 14}
        if path == "/n4n0/messages/device":
            return {"friends_known": True, "contacts": []}
        if path == "/n4n0/messages/inbox":
            return {"messages": [], "cursor": 0, "more": False}
        return None


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def say(self, known):
        if self.server.log:
            with self.server.log_lock:
                self.server.log.write(f"{time.strftime('%H:%M:%S')} {' ' if known else '?'} {self.command} {self.path}\n")
                self.server.log.flush()

    def send(self, status, body, kind="application/json"):
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def feed(self):
        """VRChat's live feed: opened, and a friend moving every 20 s, as a quiet evening's."""
        key = self.headers["Sec-WebSocket-Key"]
        accept = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
        self.wfile.write(f"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n".encode())
        n, world = 0, self.server.world
        while True:
            who = world.friend(n * 5 % world.friends)
            place = f"{world_id(n % 30)}:{20000 + n}~region(eu)"
            content = json.dumps({"userId": who["id"], "location": place, "worldId": world_id(n % 30), "canRequestInvite": True, "user": {**who, "location": place}, "world": world.world(n % 30)})
            text = json.dumps({"type": "friend-location", "content": content}).encode()
            self.wfile.write((bytes([0x81, len(text)]) if len(text) < 126 else bytes([0x81, 126]) + struct.pack(">H", len(text))) + text)
            self.wfile.flush()
            n += 1
            time.sleep(20)

    def answer(self):
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        del body
        at = urlsplit(self.path)
        q = parse_qs(at.query)
        if self.headers.get("Upgrade", "").lower() == "websocket":
            self.say(True)
            return self.feed()
        if at.path.endswith("/events"):
            self.say(True)
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Connection", "close")
            self.end_headers()
            while True:
                self.wfile.write(b": ping\n\n")
                self.wfile.flush()
                time.sleep(20)
        host, _, rest = at.path.lstrip("/").partition("/")
        if host.endswith("vrchat.cloud") or host.endswith("vrchat.com"):
            path = "/" + rest.removeprefix("api/1/")
            if path.startswith(("/image/", "/file/")):
                self.say(True)
                return self.send(200, picture(path), "image/png")
            said = self.server.world.vrchat(path, q)
        else:
            said = self.server.world.orbiters(at.path, q)
        self.say(said is not None)
        self.send(200 if said is not None else 404, json.dumps(said if said is not None else {"message": "not found", "code": "not_found"}).encode())

    do_GET = do_POST = do_PUT = do_DELETE = answer


class Server(socketserver.ThreadingMixIn, socketserver.TCPServer):
    daemon_threads = True
    allow_reuse_address = True

    def handle_error(self, *_):
        pass


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", type=int, default=0)
    ap.add_argument("--friends", type=int, default=300)
    ap.add_argument("--groups", type=int, default=6)
    ap.add_argument("--log")
    a = ap.parse_args()
    server = Server(("127.0.0.1", a.port), Handler)
    server.world, server.log, server.log_lock = World(a.friends, a.groups), open(a.log, "w", encoding="utf8") if a.log else None, threading.Lock()
    print(f"PORT {server.server_address[1]}", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
