"""The test app's stand-in account (2026-12-06): every app the sandbox starts runs with its account folders in
ROOT/accounts/<owner>, seeded by copying (never writing) the owner's, and the preflight refuses an app that resolves the
owner's own folders."""
import json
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
        self.assertTrue(json.loads(copied.read_text())['real'])
        self.assertTrue((account / 'Local' / 'Orbiters' / 'camera-panel-fit.json').exists())
        self.assertFalse((account / 'Local' / 'Orbiters' / 'UnityCache').exists())   # big caches stay out
        self.assertTrue((account / 'Roaming' / 'Unity' / 'Editor-5.x' / 'Preferences' / 'MCB' / 'production').exists())
        self.assertEqual((account / 'Local' / 'openvr' / 'openvrpaths.vrpath').read_text(), '{}')   # a private copy
        self.assertFalse(sandbox._is_link(account / 'Local' / 'openvr'))
        # the app writes its stand-in: the owner's file is unchanged
        copied.write_text('{"measured in the sandbox": 17.6}')
        self.assertEqual((sandbox.ROAMING / 'Orbiters' / 'Desktop' / 'settings.json').read_text(), '{"real": true}')
        self.assertEqual((sandbox.ROAMING / 'Orbiters' / 'Desktop' / 'settings.json').stat().st_mtime_ns, before)

    def test_a_second_start_keeps_what_the_test_app_wrote(self):
        account, _ = sandbox.app_account('keep')
        mine = account / 'Roaming' / 'Orbiters' / 'Desktop' / 'settings.json'
        mine.write_text('{"test": 1}')
        sandbox.app_account('keep')
        self.assertEqual(json.loads(mine.read_text())['test'], 1)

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


class AuditHoles(unittest.TestCase):
    """REAL-FOLDER-AUDIT.md: copied absolute destinations, the FPS booster, openvr's paths as a link, and what cannot be
    moved (registry, SteamVR) watched instead."""
    def setUp(self):
        desktop = sandbox.ROAMING / 'Orbiters' / 'Desktop'
        desktop.mkdir(parents=True, exist_ok=True)
        (desktop / 'settings.json').write_text(json.dumps({
            'sessions_dir': str(sandbox.HOME / 'Documents' / 'Orbiters' / 'Sessions'),
            'raw_captures_dir': str(sandbox.HOME / 'Documents' / 'Orbiters' / 'Raw captures'),
            'picture_folders': ['I:\VRChat pics'], 'booster': {'level': 'avatars', 'avatars_told': True}, 'keep': 7}))
        (sandbox.LOCAL / 'openvr').mkdir(parents=True, exist_ok=True)
        (sandbox.LOCAL / 'openvr' / 'openvrpaths.vrpath').write_text('{"external_drivers": ["a"]}')

    def test_the_copied_settings_point_into_the_account_and_the_booster_is_off(self):
        account, _ = sandbox.app_account('holes')
        s = json.loads((account / 'Roaming' / 'Orbiters' / 'Desktop' / 'settings.json').read_text())
        self.assertEqual(s['sessions_dir'], str(account / 'Documents' / 'Orbiters' / 'Sessions'))
        self.assertEqual(s['raw_captures_dir'], str(account / 'Documents' / 'Orbiters' / 'Raw captures'))
        self.assertEqual(s['picture_folders'], [])
        self.assertEqual(s['booster'], {'level': 'off', 'avatars_told': True})
        self.assertEqual(s['keep'], 7)
        self.assertIsNone(sandbox.account_settings_problem(account))
        # a test that turns the booster on or points somewhere real is refused at the next check
        s['booster']['level'] = 'picture'
        (account / 'Roaming' / 'Orbiters' / 'Desktop' / 'settings.json').write_text(json.dumps(s))
        self.assertIn('booster', sandbox.account_settings_problem(account))
        s['booster']['level'] = 'off'
        s['export_to'] = str(sandbox.HOME / 'Desktop')
        (account / 'Roaming' / 'Orbiters' / 'Desktop' / 'settings.json').write_text(json.dumps(s))
        self.assertIn('settings.export_to', sandbox.account_settings_problem(account))
        sandbox.app_account('holes')   # the next start does not hide an unknown path: still refused
        self.assertIn('settings.export_to', sandbox.account_settings_problem(account))

    def test_an_older_accounts_openvr_link_becomes_a_copy_and_its_target_is_kept(self):
        account = sandbox.ACCOUNTS / 'linked'
        (account / 'Local').mkdir(parents=True, exist_ok=True)
        sandbox._junction(account / 'Local' / 'openvr', sandbox.LOCAL / 'openvr')
        self.assertTrue(sandbox._is_link(account / 'Local' / 'openvr'))
        sandbox.app_account('linked')
        self.assertFalse(sandbox._is_link(account / 'Local' / 'openvr'))
        (account / 'Local' / 'openvr' / 'openvrpaths.vrpath').write_text('{"external_drivers": ["smooth"]}')
        self.assertEqual((sandbox.LOCAL / 'openvr' / 'openvrpaths.vrpath').read_text(), '{"external_drivers": ["a"]}')

    def test_the_watch_sees_a_written_file_and_a_changed_driver_list(self):
        before = sandbox.real_watch()
        since = time.time()
        self.assertEqual(sandbox.real_changes(before, since), [])
        time.sleep(0.05)
        worn = sandbox.LOCAL / 'Orbiters' / 'avatars-worn.json'
        worn.parent.mkdir(parents=True, exist_ok=True)
        worn.write_text('{}')
        (sandbox.LOCAL / 'openvr' / 'openvrpaths.vrpath').write_text('{"external_drivers": ["smooth"]}')
        self.assertEqual(sorted(sandbox.real_changes(before, since)),
                         ['Local/Orbiters/avatars-worn.json', 'openvrpaths external_drivers'])
        # a file written before the app started (the installed app saving as it quit) is not the test's
        later = sandbox.real_watch()
        self.assertEqual(sandbox.real_changes(later, time.time() + 1), [])


if __name__ == '__main__':
    unittest.main()
