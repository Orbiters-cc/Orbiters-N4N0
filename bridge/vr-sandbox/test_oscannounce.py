"""oscannounce: the sandbox's mDNS answers for the test app (2026-12-12: no OSC reached a test app run with
ORBITERS_NO_NETWORK_LISTENING, so VRChat's camera was never seen)."""
import socket
import struct
import threading
import unittest
from pathlib import Path
import tempfile
from types import SimpleNamespace as NS
import psutil
import sandbox_testbase  # noqa: F401  first: every machine path into a temp folder
import oscannounce as oa


def conn(kind, port, ip='127.0.0.1', status=psutil.CONN_NONE):
    return NS(type=kind, laddr=NS(ip=ip, port=port), status=status)


class AnswerTests(unittest.TestCase):
    def test_the_answer_has_the_app_s_shape(self):
        p = oa.answer('_osc._udp.local', 'Inst', 'h.local', '127.0.0.1', 9123, 120)
        self.assertEqual(p[:12], bytes([0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 3]))
        self.assertIn(b'\x04Inst\x04_osc\x04_udp\x05local\x00', p)
        self.assertIn(struct.pack('>H', 9123) + b'\x01h\x05local\x00', p)
        self.assertTrue(p.endswith(b'\x00\x04' + socket.inet_aton('127.0.0.1')))
        ptr_ttl = len(bytes([0] * 12)) + len(b'\x04_osc\x04_udp\x05local\x00') + 4
        self.assertEqual(p[ptr_ttl:ptr_ttl + 4], struct.pack('>I', 120))
        self.assertEqual(oa.answer('_osc._udp.local', 'Inst', 'h.local', '127.0.0.1', 1, 0)[ptr_ttl:ptr_ttl + 4], struct.pack('>I', 0))


class ServicesTests(unittest.TestCase):
    def test_the_app_s_oscquery_listener_is_the_one_naming_its_osc_socket(self):
        conns = [conn(socket.SOCK_DGRAM, 50001), conn(socket.SOCK_DGRAM, 5353, '0.0.0.0'),
                 conn(socket.SOCK_STREAM, 40000, status=psutil.CONN_LISTEN), conn(socket.SOCK_STREAM, 40001, status=psutil.CONN_LISTEN),
                 conn(socket.SOCK_STREAM, 40002, '0.0.0.0', psutil.CONN_LISTEN)]
        infos = {40000: {'NAME': 'ipc'}, 40001: {'OSC_PORT': 50001}, 40002: {'OSC_PORT': 50001}}
        self.assertEqual(oa.app_services(1, conns, infos.get), (50001, 40001))

    def test_nothing_without_a_matching_osc_socket(self):
        conns = [conn(socket.SOCK_STREAM, 40001, status=psutil.CONN_LISTEN), conn(socket.SOCK_DGRAM, 50002)]
        self.assertIsNone(oa.app_services(1, conns, {40001: {'OSC_PORT': 50001}}.get))


class FirewallTests(unittest.TestCase):
    def test_the_rule_count_is_read(self):
        seen = []
        def run(cmd, **kw):
            seen.append(cmd[-1]); return NS(stdout=out)
        for out, want in (('2\n', True), ('0\n', False), ('', False), ('nonsense', False)):
            self.assertEqual(oa.firewall_allows(r"C:\it's\python.exe", run=run), want, out)
        self.assertIn("'C:\\it''s\\python.exe'", seen[0])

    def test_this_machine_answers(self):
        self.assertIn(oa.firewall_allows(r'C:\nowhere\nothing.exe'), (False,))


class AnnouncerTests(unittest.TestCase):
    def test_no_allow_rule_binds_nothing(self):
        said, bound = [], []
        a = oa.Announcer(psutil.Process().pid, 'python.exe', say=said.append, allows=lambda p: False,
                         services=lambda pid: (1, 2), sender=lambda: bound.append(1))
        a.run()
        self.assertEqual(bound, [])
        self.assertIn('no firewall Allow rule', said[0])

    def test_announces_while_the_app_lives_then_says_goodbye(self):
        sent = []
        class Sock:
            def sendto(self, p, dest): sent.append((p, dest))
            def close(self): pass
        said = []
        a = oa.Announcer(psutil.Process().pid, 'python.exe', say=said.append, allows=lambda p: True,
                         services=lambda pid: (50001, 40001), sender=Sock, every=0.01)
        t = threading.Thread(target=a.run); t.start()
        while len(sent) < 4: pass
        a.stop(); t.join(5)
        self.assertTrue(all(d == oa.MDNS for _, d in sent))
        self.assertIn(struct.pack('>H', 50001), sent[1][0])
        self.assertIn(sent[-1][0], oa.answers(a.instance, 50001, 40001, ttl=0), 'goodbye at the end')
        self.assertIn(sent[0][0], oa.answers(a.instance, 50001, 40001))
        self.assertIn('127.0.0.1:50001', said[0])


class HandTests(unittest.TestCase):
    def conn(self, port, kind=socket.SOCK_STREAM, ip='127.0.0.1', status=psutil.CONN_LISTEN):
        return NS(type=kind, status=status, laddr=NS(ip=ip, port=port))

    def test_vrchat_s_service_is_its_listener_answering_as_vrchat(self):
        infos = {5000: {'NAME': 'Something else'}, 6000: {'NAME': 'VRChat-Client-ABC123', 'OSC_PORT': 9000}}
        conns = [self.conn(5000), self.conn(6000, ip='0.0.0.0'), self.conn(7000, kind=socket.SOCK_DGRAM),
                 self.conn(8000, ip='192.168.1.2')]
        self.assertEqual(oa.vrchat_query(1, conns, info=infos.get), ('VRChat-Client-ABC123', 6000))
        self.assertIsNone(oa.vrchat_query(1, [self.conn(5000)], info=infos.get))
        self.assertIsNone(oa.vrchat_query(2**31 - 2), 'no such process')

    def test_the_line_is_what_the_app_reads(self):
        # orbiters_core::osc::handed_query: `VRChat-Client-ABCDEF 127.0.0.1:54321`.
        self.assertEqual(oa.hand_line(('VRChat-Client-ABCDEF', 54321)), 'VRChat-Client-ABCDEF 127.0.0.1:54321\n')

    def test_the_service_is_handed_replaced_and_taken_away_without_any_firewall_rule(self):
        with tempfile.TemporaryDirectory() as d:
            handed = Path(d) / 'h.txt'
            vrchat = {'pid': 11, 'found': ('VRChat-Client-A', 6000)}
            said, bound = [], []
            a = oa.Announcer(psutil.Process().pid, 'python.exe', say=said.append, allows=lambda p: False,
                             services=lambda pid: (1, 2), sender=lambda: bound.append(1), every=0.01,
                             vrchat=lambda: vrchat['pid'], handed=handed, query=lambda pid: vrchat['found'])
            a.hand()
            self.assertEqual(handed.read_text(), 'VRChat-Client-A 127.0.0.1:6000\n')
            vrchat['found'] = ('VRChat-Client-B', 6100); a.hand()
            self.assertEqual(handed.read_text(), 'VRChat-Client-B 127.0.0.1:6100\n', 'VRChat started again')
            vrchat['pid'] = None; a.hand()
            self.assertFalse(handed.exists(), 'no VRChat, no service')
            vrchat['pid'] = 11
            t = threading.Thread(target=a.run); t.start()
            while not handed.exists(): pass
            a.stop(); t.join(5)
            self.assertFalse(handed.exists(), 'taken away at the end')
            self.assertEqual(bound, [], 'nothing bound without an Allow rule')


if __name__ == '__main__':
    unittest.main()
