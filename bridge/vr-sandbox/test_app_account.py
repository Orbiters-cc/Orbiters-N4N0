"""The test app's stand-in account (2026-12-06): every app the sandbox starts runs with its account folders in
ROOT/accounts/<owner>, seeded by copying (never writing) the owner's, and the preflight refuses an app that resolves the
owner's own folders."""
import os
import subprocess
import sys
import time
import unittest

import sandbox_testbase  # noqa: F401  first: every machine path into a temp folder
import sandbox


class StandInAccount(unittest.TestCase):
    def setUp(self):
        (sandbox.ROAMING / 'Orbiters' / 'Desktop').mkdir(parents=True, exist_ok=True)
        (sandbox.ROAMING / 'Orbiters' / 'Desktop' / 'settings.json').write_text('{"real": true}')
        (sandbox.LOCAL / 'Orbiters' / 'UnityCache').mkdir(parents=True, exist_ok=True)
        (sandbox.LOCAL / 'Orbiters' / 'UnityCache' / 'big.bin').write_bytes(b'x')
        (sandbox.LOCAL / 'Orbiters' / 'camera-panel-fit.json').write_text('{"fit": 1}')
        (sandbox.LOCAL / 'openvr').mkdir(parents=True, exist_ok=True)
        (sandbox.LOCAL / 'openvr' / 'openvrpaths.vrpath').write_text('{}')
        mcb = sandbox.ROAMING / 'Unity' / 'Editor-5.x' / 'Preferences' / 'MCB'
        mcb.mkdir(parents=True, exist_ok=True)
        (mcb / 'production').write_text('signed in')

    def test_the_account_is_seeded_by_copies_and_the_real_files_are_never_written(self):
        before = (sandbox.ROAMING / 'Orbiters' / 'Desktop' / 'settings.json').stat().st_mtime_ns
        account, env = sandbox.app_account('b1207/test owner')
        self.assertEqual(account.name, 'b1207_test_owner')
        self.assertEqual(env['ORBITERS_SETUP_SANDBOX'], str(account))
        self.assertEqual(env['APPDATA'], str(account / 'Roaming'))
        self.assertEqual(env['LOCALAPPDATA'], str(account / 'Local'))
        self.assertEqual(env['USERPROFILE'], str(account / 'Home'))
        copied = account / 'Roaming' / 'Orbiters' / 'Desktop' / 'settings.json'
        self.assertEqual(copied.read_text(), '{"real": true}')
        self.assertTrue((account / 'Local' / 'Orbiters' / 'camera-panel-fit.json').exists())
        self.assertFalse((account / 'Local' / 'Orbiters' / 'UnityCache').exists())   # big caches stay out
        self.assertTrue((account / 'Roaming' / 'Unity' / 'Editor-5.x' / 'Preferences' / 'MCB' / 'production').exists())
        self.assertTrue((account / 'Local' / 'openvr' / 'openvrpaths.vrpath').exists())   # the shared link
        # the app writes its stand-in: the owner's file is unchanged
        copied.write_text('{"measured in the sandbox": 17.6}')
        self.assertEqual((sandbox.ROAMING / 'Orbiters' / 'Desktop' / 'settings.json').read_text(), '{"real": true}')
        self.assertEqual((sandbox.ROAMING / 'Orbiters' / 'Desktop' / 'settings.json').stat().st_mtime_ns, before)

    def test_a_second_start_keeps_what_the_test_app_wrote(self):
        account, _ = sandbox.app_account('keep')
        mine = account / 'Roaming' / 'Orbiters' / 'Desktop' / 'settings.json'
        mine.write_text('{"test": 1}')
        sandbox.app_account('keep')
        self.assertEqual(mine.read_text(), '{"test": 1}')

    def test_the_preflight_check_tells_an_isolated_app_from_one_on_the_owners_folders(self):
        account, env = sandbox.app_account('check')
        code = 'import time; time.sleep(30)'
        isolated = subprocess.Popen([sys.executable, '-c', code], env={**os.environ, **env})
        plain = subprocess.Popen([sys.executable, '-c', code])
        try:
            time.sleep(0.5)
            self.assertIsNone(sandbox.app_account_problem(isolated.pid, account))
            problem = sandbox.app_account_problem(plain.pid, account)
            self.assertIn('not its stand-in account', problem)
        finally:
            isolated.kill()
            plain.kill()
            isolated.wait()
            plain.wait()
        self.assertIn('cannot be inspected', sandbox.app_account_problem(plain.pid, account))


if __name__ == '__main__':
    unittest.main()
