"""The yield to the owner's headset (2026-12-07): the streamer's web/UPnP calls to the router after a link drop are not
the headset (13:36Z false yield closed the session's VRChat); every other LAN peer still is. No real process is read."""
import unittest
from collections import namedtuple
from unittest.mock import patch

import sandbox_testbase  # noqa: F401  first: every machine path into a temp folder
import sandbox

Addr = namedtuple('Addr', 'ip port')
Conn = namedtuple('Conn', 'status laddr raddr')


class FakeProcess:
    def __init__(self, conns):
        self.conns = conns

    def connections(self, kind):
        return self.conns


def connected(conns):
    with patch.object(sandbox.vrchat_life, 'game_processes', return_value=[{'pid': 12012}]), \
         patch.object(sandbox.psutil, 'Process', return_value=FakeProcess(conns)):
        return sandbox.headset_connected()


VD_CLOUD = Conn('ESTABLISHED', Addr('192.168.1.41', 38810), Addr('40.89.161.236', 38811))


class HeadsetYield(unittest.TestCase):
    def test_the_router_blip_of_12_07_does_not_yield(self):
        # as read at 13:38Z, plus the same calls still ESTABLISHED (as they were for over 10 s at 13:36Z)
        conns = [VD_CLOUD,
                 Conn('ESTABLISHED', Addr('192.168.1.41', 62821), Addr('192.168.1.254', 80)),
                 Conn('CLOSE_WAIT', Addr('192.168.1.41', 62983), Addr('192.168.1.254', 80)),
                 Conn('ESTABLISHED', Addr('192.168.1.41', 62990), Addr('192.168.1.254', 1900)),
                 Conn('ESTABLISHED', Addr('192.168.1.41', 62991), Addr('192.168.1.254', 443))]
        self.assertFalse(connected(conns))

    def test_a_headset_peer_yields(self):
        # the headset connects to the streamer: on the PC, local 3881x, remote the headset's ephemeral port
        self.assertTrue(connected([VD_CLOUD, Conn('ESTABLISHED', Addr('192.168.1.41', 38810), Addr('192.168.1.60', 41234))]))
        # any other LAN peer on an unknown port still yields (in doubt: yield)
        self.assertTrue(connected([Conn('ESTABLISHED', Addr('192.168.1.41', 50000), Addr('10.0.0.7', 38820))]))
        # even the router, when not on a web/UPnP port
        self.assertTrue(connected([Conn('ESTABLISHED', Addr('192.168.1.41', 50001), Addr('192.168.1.254', 38810))]))

    def test_internet_only_does_not_yield(self):
        self.assertFalse(connected([VD_CLOUD]))


if __name__ == '__main__':
    unittest.main()
