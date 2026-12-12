"""The sandboxed test app announced to VRChat by the sandbox itself (2026-12-12).

The test app runs with ORBITERS_NO_NETWORK_LISTENING=1: an exe at a new path that binds beyond loopback (the app's mDNS
socket on 0.0.0.0:5353) raises Windows Firewall's prompt, which dims and holds the owner's whole screen. Without its mDNS
answers VRChat never finds the app's OSC and OSCQuery services (both on 127.0.0.1), so it sends it no avatar parameter and
no camera pose ("camera reckon" never seen, b1213-cam 13:10). Measured on the sandbox's VRChat (batch-1213/tools/
mdns_probe.py): answers multicast over loopback only, or sent unicast to 127.0.0.1:5353, are never taken; the same answers
multicast from 0.0.0.0:5353 out of the default route's interface are taken at once (VRChat asked / and HOST_INFO, then
sent 4828 datagrams in 25 s).

So the sandbox makes those answers for the app: it finds the app's own loopback services (a TCP listener answering
HOST_INFO with an OSC_PORT the app's UDP socket has), and multicasts the app's answer shape (orbiters_core::osc::answer)
from this interpreter, which holds a firewall Allow rule already: no new program ever binds beyond loopback. Where this
interpreter has no Allow rule, nothing is bound and the reason is said (`firewall_allows`)."""
import json
import os
import socket
import struct
import subprocess
import threading
import time
import urllib.request

import psutil

MDNS = ('224.0.0.251', 5353)
HOST = 'orbiters-sandbox-app.local'
TTL = 120
EVERY_S = 5.0


def answer(service, instance, host, address, port, ttl):
    """orbiters_core::osc::answer: the PTR record as the answer, SRV, TXT and A as additional records (the one shape VRChat takes)."""
    def name(out, text):
        for label in [x for x in text.split('.') if x]:
            raw = label.encode()[:63]
            out.append(len(raw)); out.extend(raw)
        out.append(0)

    def record(out, owner, kind, cls, ttl, rdata):
        name(out, owner); out.extend(struct.pack('>HHIH', kind, cls, ttl, len(rdata))); out.extend(rdata)

    full = f'{instance}.{service}'
    out = bytearray([0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 3])
    ptr = bytearray(); name(ptr, full); record(out, service, 12, 1, ttl, bytes(ptr))
    srv = bytearray([0, 0, 0, 0]) + struct.pack('>H', port); name(srv, host); record(out, full, 33, 0x8001, ttl, bytes(srv))
    txt = b'txtvers=1'; record(out, full, 16, 0x8001, ttl, bytes([len(txt)]) + txt)
    record(out, host, 1, 0x8001, ttl, socket.inet_aton(address))
    return bytes(out)


def answers(instance, osc_port, query_port, ttl=TTL):
    return [answer('_oscjson._tcp.local', instance, HOST, '127.0.0.1', query_port, ttl),
            answer('_osc._udp.local', instance, HOST, '127.0.0.1', osc_port, ttl)]


def host_info(port, timeout=0.5):
    """The OSCQuery HOST_INFO a loopback TCP port answers, or None."""
    try:
        with urllib.request.urlopen(f'http://127.0.0.1:{port}/?HOST_INFO', timeout=timeout) as r:
            info = json.loads(r.read(65536).decode('utf-8', 'replace'))
        return info if isinstance(info, dict) else None
    except (OSError, ValueError):
        return None


def app_services(pid, connections=None, info=host_info):
    """(osc_port, query_port) of the app's own OSCQuery service on loopback, or None: a TCP listener of the process whose
    HOST_INFO names an OSC_PORT the process has a loopback UDP socket on."""
    try:
        conns = connections if connections is not None else psutil.Process(pid).connections(kind='inet4')
    except (psutil.Error, OSError):
        return None
    udp = {c.laddr.port for c in conns if c.type == socket.SOCK_DGRAM and c.laddr and c.laddr.ip == '127.0.0.1'}
    tcp = sorted(c.laddr.port for c in conns if c.type == socket.SOCK_STREAM and c.status == psutil.CONN_LISTEN
                 and c.laddr and c.laddr.ip == '127.0.0.1')
    for port in tcp:
        h = info(port)
        if h and isinstance(h.get('OSC_PORT'), int) and h['OSC_PORT'] in udp:
            return h['OSC_PORT'], port
    return None


def firewall_allows(program, run=subprocess.run):
    """Whether Windows Firewall has an enabled inbound Allow rule for `program` (so binding beyond loopback asks nobody)."""
    script = ("$f = Get-NetFirewallApplicationFilter -Program '" + program.replace("'", "''") + "' -ErrorAction SilentlyContinue; "
              "if ($f) { @($f | Get-NetFirewallRule | Where-Object { $_.Enabled -eq 'True' -and $_.Direction -eq 'Inbound' -and "
              "$_.Action -eq 'Allow' }).Count } else { 0 }")
    try:
        r = run(['powershell', '-NoProfile', '-NonInteractive', '-Command', script], capture_output=True, text=True, timeout=30,
                creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
        return int((r.stdout or '0').strip() or 0) > 0
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return False


def primary_ipv4():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    try:
        s.connect(('192.0.2.1', 9)); return s.getsockname()[0]
    finally:
        s.close()


def mdns_sender():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(('0.0.0.0', 5353))
    s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_IF, socket.inet_aton(primary_ipv4()))
    s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_LOOP, 1)
    return s


def vrchat_query(pid, connections=None, info=host_info):
    """(name, port) of the OSCQuery service of the VRChat process `pid`, or None: its TCP listener (loopback or every
    interface) answering HOST_INFO with a `VRChat-Client-*` NAME. The other way round from the announcements: the test app
    cannot browse mDNS for it (that listens on the network), so the sandbox finds it here, without binding anything, and
    hands it to the app in a file (ORBITERS_VRCHAT_OSCQUERY_FILE, read by orbiters_core::osc only in a no-listening run)."""
    try:
        conns = connections if connections is not None else psutil.Process(pid).connections(kind='inet4')
    except (psutil.Error, OSError):
        return None
    tcp = sorted({c.laddr.port for c in conns if c.type == socket.SOCK_STREAM and c.status == psutil.CONN_LISTEN
                  and c.laddr and c.laddr.ip in ('127.0.0.1', '0.0.0.0')})
    for port in tcp:
        h = info(port)
        if h and str(h.get('NAME', '')).startswith('VRChat-Client-'):
            return h['NAME'], port
    return None


def hand_line(found):
    """The handed file's one line (orbiters_core::osc::handed_query)."""
    return f'{found[0]} 127.0.0.1:{found[1]}\n'


class Announcer:
    """Announces one test app while its process lives; says goodbye (TTL 0) when it ends or `stop()`. With `vrchat` (a
    callable giving the session's VRChat pid or None) and `handed` (a path), it also hands VRChat's OSCQuery service to the
    app in that file, and takes the file away at the end; that needs no firewall rule."""

    def __init__(self, pid, program, say=print, allows=firewall_allows, services=app_services, sender=mdns_sender, every=EVERY_S,
                 vrchat=None, handed=None, query=vrchat_query):
        self.pid, self.program, self.say, self.allows, self.services, self.sender, self.every = pid, program, say, allows, services, sender, every
        self.vrchat, self.handed, self.query, self.handed_now = vrchat, handed, query, None
        self.stopped = threading.Event()
        self.instance = f'Orbiters-Sandbox-{pid}'
        self.thread = threading.Thread(target=self.run, name='osc-announce', daemon=True)

    def start(self):
        self.thread.start(); return self

    def stop(self):
        self.stopped.set()

    def hand(self):
        """Writes the VRChat service found now in the handed file (atomically), or removes it when there is none."""
        if not self.handed:
            return
        pid = self.vrchat()
        found = self.query(pid) if pid else None
        if found == self.handed_now:
            return
        self.handed_now = found
        if found:
            tmp = self.handed.with_name(self.handed.name + '.tmp')
            tmp.write_text(hand_line(found), encoding='utf-8'); os.replace(tmp, self.handed)
            self.say(f'osc hand: VRChat {pid} OSCQuery {found[0]} at 127.0.0.1:{found[1]} -> {self.handed}')
        else:
            self.unhand()
            self.say('osc hand: no VRChat OSCQuery service now')

    def unhand(self):
        if self.handed:
            try: self.handed.unlink()
            except FileNotFoundError: pass

    def run(self):
        announcing = self.allows(self.program)
        if not announcing:
            self.say(f'osc announce: not done: {self.program} has no firewall Allow rule (binding beyond loopback could prompt the owner); '
                     'VRChat will not find the test app')
            if not self.handed:
                return
        sock, sent, ports = None, 0, None
        try:
            while not self.stopped.is_set() and psutil.pid_exists(self.pid):
                try: self.hand()
                except (OSError, KeyError, TypeError) as e: self.say(f'osc hand: {e!r}')
                if not announcing:
                    self.stopped.wait(self.every); continue
                found = self.services(self.pid)
                if found and found != ports:
                    if ports and sock:
                        for p in answers(self.instance, *ports, ttl=0): sock.sendto(p, MDNS)
                    ports = found
                    self.say(f'osc announce: test app {self.pid} OSC 127.0.0.1:{found[0]}, OSCQuery 127.0.0.1:{found[1]}')
                if ports:
                    if sock is None:
                        sock = self.sender()
                    for p in answers(self.instance, *ports): sock.sendto(p, MDNS)
                    sent += 1
                self.stopped.wait(self.every)
            if sock and ports:
                for p in answers(self.instance, *ports, ttl=0): sock.sendto(p, MDNS)
            self.say(f'osc announce: test app {self.pid} done ({sent} announcements)')
        except OSError as e:
            self.say(f'osc announce: stopped: {e}')
        finally:
            if sock:
                sock.close()
            self.unhand()
