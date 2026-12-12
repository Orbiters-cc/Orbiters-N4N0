"""Turns on the shared sandbox session: lease rules, the controller's handling of them, and the EAC guards."""
import json
from pathlib import Path
import tempfile
import threading
import unittest
from unittest.mock import patch

import lease
import sandbox_testbase  # first: every machine path into a temp folder
import sandbox
import vrchat_life


class LeaseRules(unittest.TestCase):
    def test_first_caller_gets_the_turn_and_the_next_waits(self):
        s = lease.new_state(0)
        self.assertEqual(lease.acquire(s, 'a', 1)[0], 'granted')
        result, reason = lease.acquire(s, 'b', 2)
        self.assertEqual(result, 'wait')
        self.assertIn('a holds', reason)

    def test_reacquire_by_the_holder_keeps_its_token(self):
        s = lease.new_state(0)
        token = lease.acquire(s, 'a', 1)[1]
        self.assertEqual(lease.acquire(s, 'a', 5), ('granted', token))
        self.assertEqual(s['holder']['renewed'], 5)

    def test_turns_go_first_come_first_served(self):
        s = lease.new_state(0)
        token = lease.acquire(s, 'a', 0)[1]
        lease.acquire(s, 'b', 1)
        lease.acquire(s, 'c', 2)
        lease.end_turn(s, 3, 'released', 'a', token)
        self.assertEqual(lease.acquire(s, 'c', 4)[0], 'wait')      # b came first
        self.assertEqual(lease.acquire(s, 'b', 5)[0], 'granted')

    def test_a_waiter_that_stops_polling_loses_its_place(self):
        s = lease.new_state(0)
        token = lease.acquire(s, 'a', 0)[1]
        lease.acquire(s, 'b', 1)                                  # b never polls again
        lease.acquire(s, 'c', 2)
        later = 2 + lease.WAITER_STALE_S + 1
        lease.acquire(s, 'c', later - 1)
        lease.end_turn(s, later, 'released', 'a', token)
        self.assertEqual(lease.acquire(s, 'c', later)[0], 'granted')

    def test_only_the_holder_with_its_token_may_act(self):
        s = lease.new_state(0)
        token = lease.acquire(s, 'a', 0)[1]
        lease.check(s, 'a', token, 'pose', 10)
        self.assertEqual(s['holder']['renewed'], 10)
        for owner, tok in [('b', token), ('a', 'forged'), (None, None)]:
            with self.assertRaisesRegex(lease.LeaseError, 'Not your turn'):
                lease.check(s, owner, tok, 'pose', 11)
        self.assertEqual(s['holder']['renewed'], 10)

    def test_nobody_may_drive_without_a_turn_but_anyone_may_look(self):
        s = lease.new_state(0)
        with self.assertRaisesRegex(lease.LeaseError, 'take a turn first'):
            lease.check(s, 'a', 'x', 'input', 1)
        for action in ('status', 'acquire', 'yield'):
            lease.check(s, None, None, action, 1)

    def test_a_cut_off_holder_goes_stale_and_the_next_agent_takes_over(self):
        s = lease.new_state(0)
        lease.acquire(s, 'cut-off', 0)
        self.assertFalse(lease.stale(s['holder'], lease.STALE_S))
        self.assertTrue(lease.stale(s['holder'], lease.STALE_S + 1))
        now = lease.STALE_S + 1
        result, reason = lease.acquire(s, 'next', now)
        self.assertEqual(result, 'wait')
        self.assertIn('stale', reason)
        ended = lease.end_turn(s, now, 'taken over by next')
        self.assertEqual(ended['owner'], 'cut-off')
        self.assertEqual(lease.acquire(s, 'next', now)[0], 'granted')
        with self.assertRaisesRegex(lease.LeaseError, 'ended'):
            lease.renew(s, 'cut-off', ended['token'], now)
        self.assertEqual([h['event'] for h in s['history']], ['granted', 'taken over by next', 'granted'])

    def test_release_needs_the_holders_token(self):
        s = lease.new_state(0)
        token = lease.acquire(s, 'a', 0)[1]
        with self.assertRaises(lease.LeaseError):
            lease.end_turn(s, 1, 'released', 'a', 'wrong')
        self.assertIsNotNone(s['holder'])
        lease.end_turn(s, 1, 'released', 'a', token)
        self.assertIsNone(s['holder'])

    def test_idle_shutdown_counts_from_the_last_turn_only(self):
        s = lease.new_state(0)
        self.assertTrue(lease.idle_expired(s, lease.IDLE_S + 1))
        token = lease.acquire(s, 'a', 10)[1]
        self.assertFalse(lease.idle_expired(s, 10 + 10 * lease.IDLE_S))  # a held turn never idles out
        lease.end_turn(s, 100, 'released', 'a', token)
        self.assertFalse(lease.idle_expired(s, 100 + lease.IDLE_S))
        self.assertTrue(lease.idle_expired(s, 101 + lease.IDLE_S))

    def test_public_view_never_shows_the_token(self):
        s = lease.new_state(0)
        token = lease.acquire(s, 'a', 0)[1]
        lease.acquire(s, 'b', 1)
        view = lease.public(s, 2)
        self.assertNotIn(token, json.dumps(view))
        self.assertEqual(view['holder']['owner'], 'a')
        self.assertEqual(view['waiting'], ['b'])

    def test_owner_name_is_required(self):
        with self.assertRaises(lease.LeaseError):
            lease.acquire(lease.new_state(0), '', 0)


class FakeSession(sandbox.Session):
    """The controller's turn handling without SteamVR, VRChat or files."""
    def __init__(self, folder):
        super().__init__()
        self.j = {'session': 's', 'processes': [], 'files': []}
        self.shared = sandbox.Shared()
        self.mutex = 1
        self.ended = []
        self.stopped_apps = []

    def neutral(self):
        self.ended.append('neutral')
        return {'inputs_released': True}

    def vrchat(self):
        return None


class SessionTurns(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        root = Path(self.folder.name)
        self.patches = [patch.multiple(sandbox, ROOT=root, LEASES=root / 'leases', STATE=root / 'state.json',
                                       JOURNAL=root / 'journal.json', YIELD=root / 'YIELD', EAC_LOG=root / 'eac.jsonl'),
                        patch.object(sandbox, 'stop_app', side_effect=lambda app: 'quit' if app else None)]
        for p in self.patches:
            p.start()
        self.s = FakeSession(root)
        self.s.eac = vrchat_life.Log(root / 'eac.jsonl')

    def tearDown(self):
        for p in reversed(self.patches):
            p.stop()
        self.folder.cleanup()

    def ask(self, owner, action, **args):
        token = None
        try:
            token = json.loads(sandbox.owner_file(owner).read_text())['token']
        except OSError:
            pass
        return self.s.handle({'action': action, 'lease_owner': owner, 'lease_token': token, **args})

    def test_two_agents_take_turns_and_release_resets_to_neutral(self):
        self.assertTrue(self.s.handle({'action': 'acquire', 'owner': 'a'})['granted'])
        self.assertFalse(self.s.handle({'action': 'acquire', 'owner': 'b'})['granted'])
        with self.assertRaisesRegex(lease.LeaseError, 'Not your turn'):
            self.ask('b', 'menu', menu='close')
        self.s.lease['holder']['app'] = {'pid': 1, 'create_time': 1, 'exe': 'a.exe'}
        report = self.ask('a', 'release')
        self.assertEqual(report['app'], 'quit')
        self.assertEqual(self.s.ended, ['neutral'])
        self.assertFalse(sandbox.owner_file('a').exists())
        self.assertTrue(self.s.handle({'action': 'acquire', 'owner': 'b'})['granted'])
        self.assertFalse(self.s.stop.is_set())   # the session itself stays up

    def test_legacy_stop_from_the_holder_only_ends_its_turn(self):
        self.s.handle({'action': 'acquire', 'owner': 'a'})
        self.assertTrue(self.ask('a', 'stop')['released'])
        self.assertFalse(self.s.stop.is_set())

    def test_nobody_but_the_holder_can_shut_the_session_down_without_force(self):
        self.s.handle({'action': 'acquire', 'owner': 'a'})
        with self.assertRaisesRegex(lease.LeaseError, 'holds the sandbox'):
            self.ask('b', 'shutdown')
        with self.assertRaisesRegex(lease.LeaseError, 'Not your turn'):
            self.ask('b', 'stop')
        self.assertFalse(self.s.stop.is_set())
        self.ask('a', 'shutdown')
        self.assertTrue(self.s.stop.is_set())
        self.assertEqual(self.s.ended, ['neutral'])

    def test_a_stale_turn_is_taken_over_at_the_next_acquire(self):
        self.s.handle({'action': 'acquire', 'owner': 'cut-off'})
        self.s.lease['holder']['renewed'] -= lease.STALE_S + 5
        answer = self.s.handle({'action': 'acquire', 'owner': 'next'})
        self.assertTrue(answer['granted'])
        self.assertEqual(self.s.ended, ['neutral'])
        events = [e['event'] for e in self.s.lease['history']]
        self.assertIn('taken over by next', events)

    def test_the_idle_countdown_starts_after_a_long_release_not_before(self):
        self.s.handle({'action': 'acquire', 'owner': 'a'})
        clock = [1000.0]
        def slow_neutral():
            clock[0] += lease.IDLE_S + 30          # a release that took longer than the idle limit
            return {}
        with patch.object(sandbox.time, 'time', side_effect=lambda: clock[0]), patch.object(self.s, 'neutral', side_effect=slow_neutral),                 patch.object(sandbox, 'owner_wants_vr', return_value=None):
            self.ask('a', 'release')
            self.s.tick()
        self.assertFalse(self.s.stop.is_set())

    def test_stick_locomotion_is_reported_to_the_next_turn(self):
        self.s.handle({'action': 'acquire', 'owner': 'a'})
        with patch.object(sandbox.kernel, 'WaitForSingleObject', return_value=0), patch.object(sandbox.kernel, 'ReleaseMutex'):
            self.ask('a', 'pose', device='head', position=[0, 1.6, 0], rotation=[1, 0, 0, 0])
            self.assertFalse(self.s.j.get('moved', False))      # head poses move the view, not the avatar
            self.ask('a', 'input', device='left', input='stick_y', value=1)
        self.assertTrue(self.s.handle({'action': 'release', 'lease_owner': 'a',
                                       'lease_token': json.loads(sandbox.owner_file('a').read_text())['token']})['avatar_moved_since_launch'])
        self.assertTrue(self.s.handle({'action': 'acquire', 'owner': 'b'})['avatar_moved_since_launch'])

    def test_a_second_vrchat_launch_is_refused_while_one_runs(self):
        self.s.handle({'action': 'acquire', 'owner': 'a'})
        with patch.object(self.s, 'vrchat', return_value={'pid': 1, 'create_time': 1}):
            with self.assertRaisesRegex(RuntimeError, 'already runs'):
                self.ask('a', 'vrchat', world_id='wrld_' + '0' * 8 + '-0000-0000-0000-' + '0' * 12,
                         instance='1~private(usr_' + '0' * 8 + '-0000-0000-0000-' + '0' * 12 + ')~region(eu)',
                         user_id='usr_' + '0' * 8 + '-0000-0000-0000-' + '0' * 12)

    def test_the_tick_ends_a_stale_turn_then_idles_the_session_out(self):
        self.s.handle({'action': 'acquire', 'owner': 'a'})
        self.s.lease['holder']['renewed'] -= lease.STALE_S + 5
        with patch.object(sandbox, 'owner_wants_vr', return_value=None):
            self.s.tick()
            self.assertIsNone(self.s.lease['holder'])
            self.assertFalse(self.s.stop.is_set())
            self.s.lease['idle_since'] -= lease.IDLE_S + 1
            self.s.tick()
        self.assertTrue(self.s.stop.is_set())
        self.assertIn('idle', self.s.shutdown_reason)

    def test_the_owner_putting_his_headset_on_ends_the_session_after_a_short_hold(self):
        self.s.handle({'action': 'acquire', 'owner': 'a'})
        wants = "the owner's headset connected through Virtual Desktop"
        with patch.object(sandbox, 'owner_wants_vr', return_value=wants), patch.object(sandbox.time, 'time') as clock:
            clock.return_value = 1000
            self.s.tick()
            self.assertFalse(self.s.stop.is_set())
            clock.return_value = 1000 + sandbox.HEADSET_HOLD_S
            self.s.tick()
        self.assertTrue(self.s.stop.is_set())
        self.assertIn('headset', self.s.j['yielded'])

    def test_a_yield_file_ends_the_session_at_once(self):
        self.s.handle({'action': 'acquire', 'owner': 'a'})
        sandbox.YIELD.write_text('now')
        with patch.object(sandbox, 'headset_connected', return_value=False):
            self.s.tick()
        self.assertTrue(self.s.stop.is_set())
        self.assertFalse(sandbox.YIELD.exists())
        self.assertIsNone(self.s.lease['holder'])

    def test_requests_renew_the_turn(self):
        self.s.handle({'action': 'acquire', 'owner': 'a'})
        self.s.lease['holder']['renewed'] = 0
        with patch.object(sandbox.kernel, 'WaitForSingleObject', return_value=0), patch.object(sandbox.kernel, 'ReleaseMutex'):
            self.ask('a', 'menu', menu='close')
        self.assertGreater(self.s.lease['holder']['renewed'], 0)

    def test_the_app_logs_folder_may_never_be_the_owners(self):
        self.s.handle({'action': 'acquire', 'owner': 'a'})
        exe = sandbox.ROOT / 'test.exe'
        exe.write_bytes(b'')
        real = sandbox.LOCAL / 'Orbiters' / 'logs'
        with self.assertRaisesRegex(ValueError, "owner's own"):
            self.ask('a', 'app', app_exe=str(exe), logs=str(real))


    def test_the_test_app_never_listens_on_the_network(self):
        # 2026-12-12: a test app that bound every interface raised the firewall's screen-wide prompt on the owner's desktop.
        self.s.handle({'action': 'acquire', 'owner': 'a'})
        self.s.j['installed_app_stopped'] = True
        exe = sandbox.ROOT / 'test.exe'
        exe.write_bytes(b'')
        with patch.dict(sandbox.os.environ, {}, clear=False), \
                patch.object(sandbox.subprocess, 'Popen') as popen, \
                patch.object(sandbox, 'app_account', return_value=(sandbox.ROOT / 'account', {})), \
                patch.object(sandbox.psutil, 'Process'), patch.object(sandbox, 'atomic_json'):
            sandbox.os.environ.pop('ORBITERS_NO_NETWORK_LISTENING', None)
            popen.return_value.pid = 7
            self.ask('a', 'app', app_exe=str(exe), logs=str(sandbox.ROOT / 'logs'))
        self.assertEqual(popen.call_args.kwargs['env'].get('ORBITERS_NO_NETWORK_LISTENING'), '1')

    def test_the_test_app_is_announced_to_vrchat_by_the_sandbox(self):
        # 2026-12-12: without its own mDNS answers VRChat sent the test app no OSC (no camera pose, b1213-cam 13:10).
        self.s.handle({'action': 'acquire', 'owner': 'a'})
        self.s.j['installed_app_stopped'] = True
        exe = sandbox.ROOT / 'test.exe'
        exe.write_bytes(b'')
        with patch.object(sandbox.subprocess, 'Popen') as popen, \
                patch.object(sandbox, 'app_account', return_value=(sandbox.ROOT / 'account', {})), \
                patch.object(sandbox.psutil, 'Process'), patch.object(sandbox, 'atomic_json'), \
                patch.object(sandbox, 'announce_app') as announce:
            popen.return_value.pid = 7
            self.ask('a', 'app', app_exe=str(exe), logs=str(sandbox.ROOT / 'logs'))
        self.assertEqual(announce.call_args.args[0], 7)
        handed = announce.call_args.args[2]
        self.assertEqual(popen.call_args.kwargs['env']['ORBITERS_VRCHAT_OSCQUERY_FILE'], str(handed), 'the app reads the handed file')
        self.assertEqual(handed.parent, sandbox.ROOT / 'handed')
        self.assertIsNone(announce.call_args.args[1](), 'no VRChat in this session: nothing to hand')
        self.assertIsNone(sandbox.announce_app(7), 'a test base announces nothing')


class TurnTokens(unittest.TestCase):
    def test_autolaunch_is_switched_off_and_restored_byte_for_byte(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder); apps = root / 'vrappconfig'; apps.mkdir()
            original = b'{\r\n   "autolaunch" : true,\r\n   "last_launch_time" : "0"\r\n}\r\n'
            (apps / 'cc.orbiters.n4n0.vrappconfig').write_bytes(original)
            (apps / 'other.vrappconfig').write_text('{"autolaunch": false}')
            j = {'session': 't', 'files': [], 'processes': [], 'restored': False}
            with patch.multiple(sandbox, ROOT=root, LOCK=root / 'lock', JOURNAL=root / 'journal'), patch.object(sandbox, 'processes', return_value=[]):
                sandbox.backup(j, apps, tree=True); sandbox.atomic_json(sandbox.JOURNAL, j)
                self.assertEqual(sandbox.disable_autolaunch(apps), ['cc.orbiters.n4n0'])
                self.assertFalse(json.loads((apps / 'cc.orbiters.n4n0.vrappconfig').read_text())['autolaunch'])
                sandbox.restore()
            self.assertEqual((apps / 'cc.orbiters.n4n0.vrappconfig').read_bytes(), original)


    def test_the_test_programs_environment_identifies_its_turn(self):
        with patch.dict(sandbox.os.environ, {'ORBITERS_VR_SANDBOX_OWNER': 'x', 'ORBITERS_VR_SANDBOX_LEASE': 't'}):
            self.assertEqual(sandbox.lease_args(), ('x', 't'))
        with tempfile.TemporaryDirectory() as folder, patch.object(sandbox, 'LEASES', Path(folder)):
            sandbox.owner_file('vr1113b/shell').write_text(json.dumps({'token': 'saved'}))
            with patch.dict(sandbox.os.environ, {}, clear=False):
                sandbox.os.environ.pop('ORBITERS_VR_SANDBOX_OWNER', None)
                self.assertEqual(sandbox.lease_args('vr1113b/shell'), ('vr1113b/shell', 'saved'))

    def test_the_documented_call_order_parses_and_says_when_no_session_runs(self):
        with patch.object(sandbox, 'controller_alive', return_value=None):
            for argv in (['call', '--owner', 'x', '{"action":"menu"}'], ['call', '{"action":"menu"}', '--owner', 'x']):
                with self.assertRaisesRegex(SystemExit, 'No shared sandbox session'):
                    sandbox.main(argv)

    def test_render_sizes(self):
        self.assertEqual(sandbox.parse_render('2112x2304'), [2112, 2304])
        self.assertEqual(sandbox.parse_render('default'), sandbox.DEFAULT_RENDER)
        self.assertIsNone(sandbox.parse_render(None))
        with self.assertRaises(ValueError):
            sandbox.parse_render('100x100')

    def test_only_a_local_network_peer_counts_as_a_headset(self):
        self.assertTrue(sandbox.private_address('192.168.1.60'))
        self.assertTrue(sandbox.private_address('10.0.0.2'))
        self.assertFalse(sandbox.private_address('40.89.161.236'))   # VD's internet service, always connected
        self.assertFalse(sandbox.private_address('127.0.0.1'))


class AntiCheatGuards(unittest.TestCase):
    def snap(self, services=('STOPPED', 'ABSENT'), procs=()):
        return {'services': dict(zip(vrchat_life.EAC_SERVICES, ({'state': s} for s in services))), 'processes': list(procs)}

    def test_launch_waits_until_eac_stays_unloaded(self):
        busy = self.snap(('RUNNING', 'STOP_PENDING'), [{'name': 'EasyAntiCheat_EOS.exe', 'pid': 5}])
        states = iter([busy, busy, self.snap(), self.snap(), busy, self.snap()] + [self.snap()] * 50)
        clock = [0.0]
        def sleep(s): clock[0] += s
        with tempfile.TemporaryDirectory() as folder, patch.object(vrchat_life, 'snapshot', side_effect=lambda: next(states)):
            log = vrchat_life.Log(Path(folder) / 'log')
            waited = vrchat_life.wait_idle(log, 'test', timeout=60, margin=2, sleep=sleep, clock=lambda: clock[0])
            self.assertGreaterEqual(waited, 4)    # the busy blip reset the calm period
            self.assertIn('eac_idle', log.path.read_text())

    def test_launch_refuses_when_eac_never_unloads(self):
        busy = self.snap(('STOPPED', 'STOP_PENDING'))
        clock = [0.0]
        def sleep(s): clock[0] += s
        with tempfile.TemporaryDirectory() as folder, patch.object(vrchat_life, 'snapshot', return_value=busy), \
                patch.object(vrchat_life, 'driver_events', return_value=[]):
            log = vrchat_life.Log(Path(folder) / 'log')
            with self.assertRaisesRegex(RuntimeError, 'did not unload'):
                vrchat_life.wait_idle(log, 'test', timeout=10, margin=2, sleep=sleep, clock=lambda: clock[0])
            self.assertIn('eac_busy_timeout', log.path.read_text())

    def test_idle_waits_out_a_running_driver_service_but_not_a_stopped_one(self):
        self.assertTrue(vrchat_life.idle(self.snap(('ABSENT', 'ABSENT'))))
        self.assertTrue(vrchat_life.idle(self.snap(('STOPPED', 'STOPPED'))))       # launch worked like this (16:11)
        for driver in ('RUNNING', 'STOP_PENDING', 'START_PENDING'):                # 30005 reproduced with RUNNING
            self.assertFalse(vrchat_life.idle(self.snap(('STOPPED', driver))))
        self.assertFalse(vrchat_life.idle(self.snap(('RUNNING', 'ABSENT'))))

    def test_a_launch_error_title_is_an_error_at_once(self):
        procs = [{'name': 'start_protected_game.exe', 'pid': 7, 'ppid': 0, 'create_time': 100}]
        with patch.object(vrchat_life, 'game_processes', return_value=procs), \
                patch.object(vrchat_life, 'windows_of', return_value=[{'hwnd': 9, 'title': 'Launch Error (30005)', 'rect': [0, 0, 1, 1]}]):
            self.assertEqual([p['pid'] for p in vrchat_life.error_windows(min_age_s=45, now=101)], [7])

    def test_only_an_old_bootstrapper_window_without_vrchat_is_a_launch_error(self):
        procs = [{'name': 'start_protected_game.exe', 'pid': 1, 'ppid': 0, 'create_time': 100},
                 {'name': 'start_protected_game.exe', 'pid': 2, 'ppid': 0, 'create_time': 200},
                 {'name': 'start_protected_game.exe', 'pid': 3, 'ppid': 0, 'create_time': 300},
                 {'name': 'VRChat.exe', 'pid': 4, 'ppid': 2, 'create_time': 205}]
        with patch.object(vrchat_life, 'game_processes', return_value=procs), \
                patch.object(vrchat_life, 'windows_of', return_value=[{'hwnd': 9, 'title': 'VRChat', 'rect': [0, 0, 1, 1]}]):
            found = vrchat_life.error_windows(min_age_s=45, now=330)
        self.assertEqual([p['pid'] for p in found], [1])   # 2 started VRChat, 3 is still a fresh splash

    def test_menu_state_comes_from_the_last_immobile_line(self):
        with tempfile.TemporaryDirectory() as folder:
            log = Path(folder) / 'output_log_x.txt'
            with patch.object(vrchat_life, 'vrchat_log_for', return_value=log):
                log.write_text('2026.11.13 15:51:13 Debug - nothing about menus\n')
                self.assertIsNone(vrchat_life.menu_open(0))
                log.write_text('x Immobile status changed to: True\ny Immobile status changed to: False\n')
                self.assertFalse(vrchat_life.menu_open(0))
                with log.open('a') as out:
                    out.write('z [IK Debug Log] Immobile status changed to: True\n')
                self.assertTrue(vrchat_life.menu_open(0))

    def test_join_is_read_from_the_vrchat_log_after_the_request(self):
        with tempfile.TemporaryDirectory() as folder:
            log = Path(folder) / 'output_log_x.txt'
            log.write_text('2026.11.13 12:00:00 Debug - [Behaviour] Joining wrld_a:1~private(u)\n'
                           '2026.11.13 12:00:05 Debug - [Behaviour] Finished entering world.\n'
                           '2026.11.13 12:10:00 Debug - [Behaviour] Joining wrld_a:1~private(u)\n')
            since = vrchat_life.time.mktime((2026, 11, 13, 12, 5, 0, 0, 0, -1))
            with patch.object(vrchat_life, 'vrchat_log_for', return_value=log):
                self.assertEqual(vrchat_life.joined(0, 'wrld_a:1~private(u)', since), (True, False))
                with log.open('a') as out:
                    out.write('2026.11.13 12:10:09 Debug - [Behaviour] Finished entering world.\n')
                self.assertEqual(vrchat_life.joined(0, 'wrld_a:1~private(u)', since), (True, True))


if __name__ == '__main__':
    unittest.main()


class OnlyOwnBootstrappers(unittest.TestCase):
    """SBX-14: the launch-error closer acts only on bootstrappers of the sandbox's own launch.exe."""
    ERROR = [{'hwnd': 9, 'title': 'Launch Error (30005)', 'rect': [0, 0, 1, 1]}]

    def test_a_foreign_launch_error_is_left_alone_and_logged_once(self):
        procs = [{'name': 'start_protected_game.exe', 'pid': 7, 'ppid': 555, 'create_time': 100},   # the owner's / a bridge's
                 {'name': 'start_protected_game.exe', 'pid': 8, 'ppid': 40, 'create_time': 100}]    # ours
        owned = [{'pid': 40, 'create_time': 99}]
        with tempfile.TemporaryDirectory() as folder:
            log = vrchat_life.Log(Path(folder) / 'eac.jsonl')
            with patch.object(vrchat_life, 'game_processes', return_value=procs), patch.object(vrchat_life, 'windows_of', return_value=self.ERROR):
                self.assertEqual([p['pid'] for p in vrchat_life.error_windows(now=101, owned=owned, log=log)], [8])
                vrchat_life.error_windows(now=102, owned=owned, log=log)
            lines = (Path(folder) / 'eac.jsonl').read_text().splitlines()
        self.assertEqual(len(lines), 1)
        self.assertIn('foreign_bootstrapper_left_alone', lines[0])

    def test_a_reused_parent_pid_is_not_ours(self):
        procs = [{'name': 'start_protected_game.exe', 'pid': 7, 'ppid': 40, 'create_time': 50}]   # older than our launch
        with patch.object(vrchat_life, 'game_processes', return_value=procs), patch.object(vrchat_life, 'windows_of', return_value=self.ERROR):
            self.assertEqual(vrchat_life.error_windows(now=101, owned=[{'pid': 40, 'create_time': 99}]), [])

    def test_before_the_first_launch_nothing_is_closed(self):
        procs = [{'name': 'start_protected_game.exe', 'pid': 7, 'ppid': 555, 'create_time': 100}]
        with patch.object(vrchat_life, 'game_processes', return_value=procs), patch.object(vrchat_life, 'windows_of', return_value=self.ERROR), \
                patch.object(vrchat_life.user32, 'PostMessageW', side_effect=AssertionError('closed a foreign window')):
            self.assertEqual(vrchat_life.close_error_windows(vrchat_life.Log(Path(sandbox_testbase.BASE) / 'e.jsonl'), sandbox_testbase.BASE, owned=[]), [])

    def test_the_session_records_its_launch_and_passes_it(self):
        s = sandbox.Session()
        s.j = {'processes': []}
        seen = []
        with patch.object(sandbox.vrchat_life, 'wait_idle', side_effect=lambda *a, **k: seen.append(list(k['owned'])) or 0), \
                patch.object(sandbox.vrchat_life, 'Sampler'), patch.object(sandbox, 'atomic_json'), \
                patch.object(sandbox.subprocess, 'Popen') as popen, patch.object(sandbox.Session, 'record'), \
                patch.object(sandbox.Session, 'vrchat', return_value={'pid': 5, 'create_time': 2e9}):
            popen.return_value.pid = 4321
            s.launch('vrchat://launch?ref=orbiters.cc&id=x', 0)
        self.assertEqual(seen, [[]])
        self.assertEqual([l['pid'] for l in s.j['launches']], [4321])
