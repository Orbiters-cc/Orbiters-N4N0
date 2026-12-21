"""Turns the calibration check on in a running sandbox test app (batch 1227, 2026-12-20).

Since 0.3.17-nightly.9 the app clears `calibration_check` at every start (`calcheck::not_carried_over`, service.rs): a switch written
into the stand-in's settings.json before the start never reaches the overlay, and no recording begins (the 06:00Z turn lost five
runs so). While the app runs, the check is turned on by the same settings patch the headset's Settings row sends: this client reads
the service's port and token on the test app's own overlay command line (`--service <port> <token>`), says hello as role `orbit`
(no window, no overlay replaced) and sends `{"type":"patch_settings","patch":{"calibration_check":true}}`. Proven offline by the
desktop test `the_calibration_check_is_cleared_at_a_start_and_turned_on_by_a_patch_over_the_link` (the same bytes).

    python calswitch.py on --exe <staged test app> [--logs <its logs>] [--wait-s 40]   (inside a turn: the app runs in the sandbox)
    python calswitch.py self-test                                                          (no VR: against a local stand-in service)

`on` refuses any process whose executable is not under the sandbox root (never the owner's installed app). With `--logs`, it waits
for the overlay's "calibration check: recording" line in vr-test.log and exits 0 only then (1: no line in time).
"""
import argparse
import json
import socket
import sys
import threading
import time
from pathlib import Path

ROOT = Path(str(Path.home())+r'\.orbiters-build\vr-sandbox').resolve()
START_LINE = 'calibration check: recording'


def hello(port, token):
    return (json.dumps({'type': 'hello', 'token': token, 'role': 'orbit', 'pid': 4242}, separators=(',', ':')) + '\n').encode()


PATCH = b'{"type":"patch_settings","patch":{"calibration_check":true}}\n'


def endpoint_of(exe):
    """(port, token, pid) from the test app's process started from `exe` whose command line carries `--service`."""
    import psutil
    exe = Path(exe).resolve()
    if not exe.is_relative_to(ROOT):
        raise SystemExit(f'{exe} is not under the sandbox root: refused')
    for p in psutil.process_iter(['pid', 'exe', 'cmdline']):
        try:
            path, cmd = p.info['exe'], p.info['cmdline'] or []
        except (psutil.Error, OSError):
            continue
        if not path or Path(path).resolve() != exe or '--service' not in cmd:
            continue
        i = cmd.index('--service')
        if i + 2 < len(cmd) and cmd[i + 1].isdigit():
            return int(cmd[i + 1]), cmd[i + 2], p.info['pid']
    return None


def send(port, token, hold_s=1.0):
    with socket.create_connection(('127.0.0.1', port), timeout=5) as s:
        s.sendall(hello(port, token))
        s.sendall(PATCH)
        # Read what the service sends for a moment (its first snapshot), so the patch is taken before the link goes.
        s.settimeout(0.2)
        end = time.time() + hold_s
        while time.time() < end:
            try:
                if not s.recv(65536):
                    break
            except socket.timeout:
                pass


def started(logs, since):
    f = Path(logs) / 'vr-test.log'
    if not f.is_file():
        return None
    for line in f.read_text(encoding='utf-8', errors='replace').splitlines():
        if line[:20] >= since and START_LINE in line:
            return line
    return None


def on(a):
    since = time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime(time.time() - 1))
    end = time.time() + a.wait_s
    ep = None
    while time.time() < end and ep is None:
        ep = endpoint_of(a.exe)
        if ep is None:
            time.sleep(0.5)
    if ep is None:
        print(f'no running test app from {a.exe} with a service link')
        return 1
    port, token, pid = ep
    send(port, token)
    print(f'patch sent to the service of pid {pid} (port {port})')
    if not a.logs:
        return 0
    while time.time() < end:
        line = started(a.logs, since)
        if line:
            print('started:', line[:200])
            return 0
        time.sleep(0.5)
    print(f'no "{START_LINE}" line within {a.wait_s:.0f} s')
    return 1


def self_test(_a):
    """A local stand-in service: the client's two lines arrive, in order, and parse as the app's ToService (type tags)."""
    srv = socket.socket()
    srv.bind(('127.0.0.1', 0))
    srv.listen(1)
    port = srv.getsockname()[1]
    got = []

    def serve():
        c, _ = srv.accept()
        c.settimeout(3)
        buf = b''
        while buf.count(b'\n') < 2:
            chunk = c.recv(4096)
            if not chunk:
                break
            buf += chunk
        got.extend(json.loads(l) for l in buf.splitlines() if l.strip())
        c.sendall(b'{"type":"snapshot"}\n')
        time.sleep(0.3)
        c.close()

    th = threading.Thread(target=serve, daemon=True)
    th.start()
    send(port, 'tok', hold_s=0.5)
    th.join(5)
    ok = len(got) == 2 and got[0] == {'type': 'hello', 'token': 'tok', 'role': 'orbit', 'pid': 4242} \
        and got[1] == {'type': 'patch_settings', 'patch': {'calibration_check': True}}
    ok &= hello(1, 'link-test') == b'{"type":"hello","token":"link-test","role":"orbit","pid":4242}\n'
    try:
        endpoint_of(r'C:\Windows\notepad.exe')
        ok = False
    except SystemExit:
        pass
    print('self-test', 'PASSED' if ok else f'FAILED {got}')
    return 0 if ok else 1


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ask.add_subparsers(dest='cmd', required=True)
    o = sub.add_parser('on')
    o.add_argument('--exe', required=True)
    o.add_argument('--logs')
    o.add_argument('--wait-s', type=float, default=40)
    sub.add_parser('self-test')
    a = ask.parse_args()
    return {'on': on, 'self-test': self_test}[a.cmd](a)


if __name__ == '__main__':
    sys.exit(main())
