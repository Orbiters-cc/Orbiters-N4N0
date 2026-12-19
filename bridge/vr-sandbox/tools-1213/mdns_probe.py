"""Does a sandboxed VRChat discover an OSCQuery service announced over LOOPBACK only (no socket bound beyond 127.0.0.1, so no
Windows Firewall prompt can appear)? Serves a fake OSC/OSCQuery service on 127.0.0.1, sends the app's mDNS answer shape
(orbiters_core::osc::answer) one way at a time, and reports whether VRChat queries the HTTP service and sends OSC.
Usage: python mdns_probe.py [mode ...]; modes: loopmcast (multicast out the loopback interface), unicast (to 127.0.0.1:5353)."""
import json, socket, struct, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

LO = '127.0.0.1'
osc = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); osc.bind((LO, 0)); osc.settimeout(0.5)
P = osc.getsockname()[1]
hits = {'http': [], 'osc': 0, 'addrs': set()}

class H(BaseHTTPRequestHandler):
    def do_GET(self):
        hits['http'].append(self.path)
        if 'HOST_INFO' in self.path:
            body = {"NAME": "Orbiters-Probe", "OSC_IP": LO, "OSC_PORT": P, "OSC_TRANSPORT": "UDP",
                    "EXTENSIONS": {"ACCESS": True, "CLIPMODE": False, "RANGE": True, "TYPE": True, "VALUE": True}}
        else:
            body = {"DESCRIPTION": "root", "FULL_PATH": "/", "ACCESS": 0, "CONTENTS": {
                "avatar": {"FULL_PATH": "/avatar", "ACCESS": 0, "CONTENTS": {"change": {"FULL_PATH": "/avatar/change", "ACCESS": 2, "TYPE": "s"}}},
                "usercamera": {"FULL_PATH": "/usercamera", "ACCESS": 0, "CONTENTS": {"Pose": {"FULL_PATH": "/usercamera/Pose", "ACCESS": 2, "TYPE": "ffffff"}}},
                "tracking": {"FULL_PATH": "/tracking", "ACCESS": 0, "CONTENTS": {"vrsystem": {"FULL_PATH": "/tracking/vrsystem", "ACCESS": 2}}}}}
        data = json.dumps(body).encode()
        self.send_response(200); self.send_header('Content-Type', 'application/json'); self.send_header('Content-Length', str(len(data))); self.end_headers()
        self.wfile.write(data)
    def log_message(self, *a): pass

http = ThreadingHTTPServer((LO, 0), H); Q = http.server_address[1]
threading.Thread(target=http.serve_forever, daemon=True).start()

def recv():
    while True:
        try:
            data, src = osc.recvfrom(65536)
        except socket.timeout:
            continue
        except OSError:
            return
        hits['osc'] += 1
        a = data.split(b'\0', 1)[0].decode(errors='replace')
        if len(hits['addrs']) < 12: hits['addrs'].add(a)
threading.Thread(target=recv, daemon=True).start()

def name(out, n):
    for l in [x for x in n.split('.') if x]:
        out.append(len(l)); out.extend(l.encode())
    out.append(0)
def record(out, owner, kind, cls, ttl, rdata):
    name(out, owner); out.extend(struct.pack('>HHIH', kind, cls, ttl, len(rdata))); out.extend(rdata)
def answer(service, inst, host, port, ttl):
    full = f'{inst}.{service}'
    out = bytearray([0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 3])
    ptr = bytearray(); name(ptr, full); record(out, service, 12, 1, ttl, ptr)
    srv = bytearray([0, 0, 0, 0]) + struct.pack('>H', port); name(srv, host); record(out, full, 33, 0x8001, ttl, srv)
    txt = b'txtvers=1'; record(out, full, 16, 0x8001, ttl, bytes([len(txt)]) + txt)
    record(out, host, 1, 0x8001, ttl, socket.inet_aton(LO))
    return bytes(out)

INST = 'Orbiters-Probe-%d' % (int(time.time()) % 100000)
HOST = 'orbiters-probe.local'
def packets(ttl):
    return [answer('_oscjson._tcp.local', INST, HOST, Q, ttl), answer('_osc._udp.local', INST, HOST, P, ttl)]

def sender():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    try:
        s.bind((LO, 5353)); bound = 'loopback:5353'
    except OSError as e:
        s.bind((LO, 0)); bound = f'loopback:any ({e})'
    s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_IF, socket.inet_aton(LO))
    s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_LOOP, 1)
    return s, bound

def real_sender():
    r = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    r.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    r.bind(('0.0.0.0', 5353))
    probe = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); probe.connect(('192.0.2.1', 9)); ip = probe.getsockname()[0]
    r.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_IF, socket.inet_aton(ip))
    r.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_LOOP, 1)
    return r

modes = sys.argv[1:] or ['loopmcast', 'unicast']
s, bound = sender()
real = real_sender() if 'realmcast' in modes else None
print(f'probe OSC 127.0.0.1:{P}, OSCQuery 127.0.0.1:{Q}, mDNS sender bound {bound}', flush=True)
for mode in modes:
    before = (len(hits['http']), hits['osc'])
    dest = (LO, 5353) if mode == 'unicast' else ('224.0.0.251', 5353)
    via = real if mode == 'realmcast' else s
    end = time.time() + 25
    while time.time() < end:
        for p in packets(120):
            try: via.sendto(p, dest)
            except OSError as e: print(mode, 'send failed:', e, flush=True); end = 0; break
        time.sleep(2)
    print(f'{mode}: http requests +{len(hits["http"]) - before[0]} {hits["http"][before[0]:before[0] + 4]}, osc datagrams +{hits["osc"] - before[1]}', flush=True)
    if hits['osc'] or hits['http']:
        print('  addresses:', sorted(hits['addrs']), flush=True)
for p in packets(0):
    for via, dest in ((s, ('224.0.0.251', 5353)), (s, (LO, 5353)), (real, ('224.0.0.251', 5353))):
        try: via and via.sendto(p, dest)
        except OSError: pass
print('goodbye sent', flush=True)
