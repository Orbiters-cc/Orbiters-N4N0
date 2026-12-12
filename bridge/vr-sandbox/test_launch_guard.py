"""The EAC launch guard (2026-12-06: DeleteFlag set after a cold restart, the 34th EAC driver install since boot): nothing
starts while EAC is marked for deletion, a cold restart or a shutdown that closes VRChat needs an approval, launches are
budgeted, and an idle session keeps a running VRChat."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import lease
import sandbox_testbase  # noqa: F401  first: every machine path into a temp folder
import sandbox
import vrchat_life
from test_lease import FakeSession

VRCHAT = {'pid': 1, 'create_time': 1, 'name': 'VRChat.exe'}


class Refusals(unittest.TestCase):
    def test_a_flagged_eac_refuses_before_anything_is_started(self):
        with patch.object(sandbox, 'eac_marked_for_deletion', return_value=True), \
                patch.object(sandbox, 'start_controller') as start, patch.object(sandbox, 'controller_alive') as alive:
            with self.assertRaisesRegex(sandbox.EacBlocked, 'reboot needed'):
                sandbox.acquire_turn('a', wait_s=1)
        start.assert_not_called()
        alive.assert_not_called()

    def test_a_cold_restart_needs_an_approval(self):
        with patch.object(sandbox, 'eac_marked_for_deletion', return_value=False), patch.object(sandbox, 'controller_alive') as alive:
            with self.assertRaisesRegex(sandbox.EacBlocked, '--cold-approved'):
                sandbox.acquire_turn('a', wait_s=1, cold=True)
            with self.assertRaisesRegex(sandbox.EacBlocked, '--cold-approved'):
                sandbox.acquire_turn('a', wait_s=1, cold=True, cold_approved='  ')
        alive.assert_not_called()

    def test_an_approved_cold_restart_still_needs_the_budget(self):
        with patch.object(sandbox, 'eac_marked_for_deletion', return_value=False), \
                patch.object(sandbox, 'eac_installs_since_boot', return_value=sandbox.LAUNCH_BUDGET_BOOT), \
                patch.object(sandbox, 'controller_alive') as alive:
            with self.assertRaisesRegex(sandbox.EacBlocked, 'since Windows started'):
                sandbox.acquire_turn('a', wait_s=1, cold=True, cold_approved='orchestrator 18:40, wrong world')
        alive.assert_not_called()

    def test_budget_rules(self):
        with patch.object(sandbox, 'eac_marked_for_deletion', return_value=False):
            with patch.object(sandbox, 'eac_installs_since_boot', return_value=3), \
                    patch.object(sandbox, 'sandbox_launches_today', return_value=0):
                self.assertIsNone(sandbox.launch_refusal())
            with patch.object(sandbox, 'eac_installs_since_boot', return_value=None), \
                    patch.object(sandbox, 'sandbox_launches_today', return_value=sandbox.LAUNCH_BUDGET_DAY):
                self.assertIn('today', sandbox.launch_refusal())   # an unreadable event log falls back to the day budget
            with patch.object(sandbox, 'eac_installs_since_boot', return_value=sandbox.LAUNCH_BUDGET_BOOT - 1), \
                    patch.object(sandbox, 'sandbox_launches_today', return_value=0):
                self.assertIsNone(sandbox.launch_refusal(1))
                self.assertIsNotNone(sandbox.launch_refusal(2))
        with patch.object(sandbox, 'eac_marked_for_deletion', return_value=True):
            self.assertIn('reboot needed', sandbox.launch_refusal())

    def test_launches_today_are_counted_from_the_eac_log(self):
        with tempfile.TemporaryDirectory() as d:
            log = Path(d) / 'eac.jsonl'
            now = sandbox.time.time()
            log.write_text(f'{{"t": {now - 60}, "event": "vrchat_launch"}}\n'
                           f'{{"t": {now - 50}, "event": "vrchat_started"}}\n'
                           '{"t": 978310861, "event": "vrchat_launch"}\n'
                           f'{{"t": {now - 10}, "event": "vrchat_launch"}}\n', encoding='utf-8')
            self.assertEqual(sandbox.sandbox_launches_today(log), 2)
            # a reboot (Windows started 30 s ago) clears the count: what it protects against is gone
            self.assertEqual(sandbox.sandbox_launches_today(log, since=now - 30), 1)


class SessionGuards(unittest.TestCase):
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

    def test_a_shutdown_that_would_close_vrchat_needs_an_approval(self):
        token = self.s.handle({'action': 'acquire', 'owner': 'a'})['token']
        ask = {'action': 'shutdown', 'lease_owner': 'a', 'lease_token': token}
        with patch.object(self.s, 'vrchat', return_value=VRCHAT):
            with self.assertRaisesRegex(sandbox.EacBlocked, '--approved'):
                self.s.handle(dict(ask))
            self.assertFalse(self.s.stop.is_set())
            self.s.handle(dict(ask, approved='orchestrator: reboot prep'))
        self.assertTrue(self.s.stop.is_set())

    def test_a_shutdown_without_vrchat_needs_nothing(self):
        token = self.s.handle({'action': 'acquire', 'owner': 'a'})['token']
        self.s.handle({'action': 'shutdown', 'lease_owner': 'a', 'lease_token': token})
        self.assertTrue(self.s.stop.is_set())

    def test_an_idle_session_keeps_a_running_vrchat(self):
        self.s.handle({'action': 'acquire', 'owner': 'a'})
        self.s.handle({'action': 'release', 'lease_owner': 'a',
                       'lease_token': self.s.lease['holder']['token']})
        self.s.lease['idle_since'] -= lease.IDLE_S + 1
        with patch.object(sandbox, 'owner_wants_vr', return_value=None), patch.object(self.s, 'vrchat', return_value=VRCHAT):
            self.s.tick()
        self.assertFalse(self.s.stop.is_set())
        with patch.object(sandbox, 'owner_wants_vr', return_value=None), patch.object(sandbox, 'processes', return_value=[]):
            self.s.tick()   # VRChat gone: the idle rule applies again
        self.assertTrue(self.s.stop.is_set())

    def test_vrchat_exiting_by_itself_is_recorded_before_the_idle_end(self):
        # 2026-12-07 23:04: SteamVR's watchdog aborted, VRChat quit, and the only record was "idle 10 min".
        self.s.handle({'action': 'acquire', 'owner': 'a'})
        self.s.handle({'action': 'release', 'lease_owner': 'a', 'lease_token': self.s.lease['holder']['token']})
        self.s.lease['idle_since'] -= lease.IDLE_S + 1
        writes = []
        with patch.object(sandbox, 'owner_wants_vr', return_value=None), patch.object(sandbox, 'processes', return_value=[]), \
                patch.object(self.s.eac, 'write', side_effect=lambda event, **kw: writes.append((event, kw))):
            with patch.object(self.s, 'vrchat', return_value=VRCHAT):
                self.s.tick()
            self.s.tick()
        events = [e for e, _ in writes]
        self.assertIn('vrchat_exited', events)
        self.assertLess(events.index('vrchat_exited'), events.index('session_end'))
        exited = dict(writes)['vrchat_exited']
        self.assertEqual(exited['steamvr'], 'no vrserver running')
        self.assertIn('after VRChat 1 exited by itself', dict(writes)['session_end']['reason'])

    def test_the_owner_taking_his_headset_back_still_ends_a_session_with_vrchat(self):
        wants = "the owner's headset connected through Virtual Desktop"
        with patch.object(sandbox, 'owner_wants_vr', return_value=wants), patch.object(self.s, 'vrchat', return_value=VRCHAT), \
                patch.object(sandbox.time, 'time') as clock:
            clock.return_value = 1000
            self.s.tick()
            clock.return_value = 1000 + sandbox.HEADSET_HOLD_S
            self.s.tick()
        self.assertTrue(self.s.stop.is_set())

    def test_a_launch_over_budget_is_refused_before_launching(self):
        self.s.handle({'action': 'acquire', 'owner': 'a'})
        token = self.s.lease['holder']['token']
        user = 'usr_' + '0' * 8 + '-0000-0000-0000-' + '0' * 12
        with patch.object(sandbox, 'launch_refusal', return_value='launch budget spent: test'), \
                patch.object(sandbox, 'processes', return_value=[]), patch.object(self.s, 'launch') as launch:
            with self.assertRaisesRegex(sandbox.EacBlocked, 'budget'):
                self.s.handle({'action': 'vrchat', 'lease_owner': 'a', 'lease_token': token,
                               'world_id': 'wrld_' + '0' * 8 + '-0000-0000-0000-' + '0' * 12,
                               'instance': '1~private(' + user + ')~region(eu)', 'user_id': user})
        launch.assert_not_called()


if __name__ == '__main__':
    unittest.main()


class BudgetFileTests(unittest.TestCase):
    """2026-12-12: the orchestrator sets the day's budget in launch-budget.json; the boot budget can only go down."""
    def budgets(self, text, today='2026-12-13'):
        import tempfile, os
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, 'launch-budget.json')
            if text is not None:
                open(path, 'w', encoding='utf-8').write(text)
            return sandbox.launch_budgets(path, today)

    def test_no_file_or_a_bad_one_keeps_the_defaults(self):
        defaults = (sandbox.LAUNCH_BUDGET_BOOT, sandbox.LAUNCH_BUDGET_DAY)
        for text in (None, '', '{', '[1]', '{"day": "ten"}', '{"day": 99}', '{"boot": 40}'):
            self.assertEqual(self.budgets(text), defaults, text)

    def test_the_day_budget_is_the_orchestrator_s(self):
        self.assertEqual(self.budgets('{"day": 10}'), (sandbox.LAUNCH_BUDGET_BOOT, 10))
        self.assertEqual(self.budgets('{"day": 10, "boot": 16}'), (16, 10))

    def test_a_dated_file_counts_on_its_date_only(self):
        self.assertEqual(self.budgets('{"day": 10, "date": "2026-12-13"}')[1], 10)
        self.assertEqual(self.budgets('{"day": 10, "date": "2026-12-12"}')[1], sandbox.LAUNCH_BUDGET_DAY)

    def test_the_refusal_follows_the_file(self):
        with patch.object(sandbox, 'eac_marked_for_deletion', return_value=False), \
                patch.object(sandbox, 'eac_installs_since_boot', return_value=0), \
                patch.object(sandbox, 'sandbox_launches_today', return_value=8), \
                patch.object(sandbox, 'launch_budgets', return_value=(20, 10)):
            self.assertIsNone(sandbox.launch_refusal(1))
        with patch.object(sandbox, 'eac_marked_for_deletion', return_value=False), \
                patch.object(sandbox, 'eac_installs_since_boot', return_value=0), \
                patch.object(sandbox, 'sandbox_launches_today', return_value=8), \
                patch.object(sandbox, 'launch_budgets', return_value=(20, 8)):
            self.assertIn('launch-budget.json', sandbox.launch_refusal(1))
