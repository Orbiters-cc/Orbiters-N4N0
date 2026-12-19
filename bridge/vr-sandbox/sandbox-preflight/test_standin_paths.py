"""standin_paths on temp folders only (REAL and ACCOUNTS patched): never the owner's real folders."""
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

import standin_paths as sp


class StandIn(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        t = Path(self.tmp.name)
        prof = t / 'Users' / 'owner'
        self.real = {'profile': prof, 'roaming': prof / 'AppData' / 'Roaming', 'local': prof / 'AppData' / 'Local',
                     'documents': prof / 'Documents'}
        for p in self.real.values():
            p.mkdir(parents=True, exist_ok=True)
        (self.real['local'] / 'Orbiters').mkdir()
        (self.real['local'] / 'orbiters-old').mkdir()
        (self.real['local'] / 'openvr').mkdir()
        self.saved = sp.REAL, sp.ACCOUNTS
        sp.REAL, sp.ACCOUNTS = self.real, prof / '.orbiters-build' / 'vr-sandbox' / 'accounts'

    def tearDown(self):
        sp.REAL, sp.ACCOUNTS = self.saved
        self.tmp.cleanup()

    def test_paths_are_the_stand_in_account(self):
        a = sp.account('b1207/camera translate')
        self.assertEqual(a, sp.ACCOUNTS / 'b1207_camera_translate')
        self.assertEqual(sp.settings_file('b1207/camera translate'), a / 'Roaming' / 'Orbiters' / 'Desktop' / 'settings.json')
        self.assertEqual(sp.app_local('b1207/camera translate'), a / 'Local' / 'Orbiters')
        self.assertTrue((a / 'Home').is_dir())

    def test_real_app_folders_raise(self):
        for p in (self.real['roaming'] / 'Orbiters' / 'Desktop' / 'settings.json', self.real['roaming'] / 'anything',
                  self.real['local'] / 'Orbiters' / 'camera-panel-fit.json', self.real['local'] / 'orbiters-old' / 'x',
                  self.real['documents'] / 'Orbiters' / 'Sessions', self.real['profile'] / 'Orbiters', self.real['profile']):
            with self.assertRaises(sp.RealPath, msg=str(p)):
                sp.check(p)
        sp.check(self.real['local'] / 'openvr' / 'openvrpaths.vrpath')   # not app data: allowed (read by SteamVR)
        sp.check(sp.vrchat_folder() / 'output_log_x.txt')

    def test_a_junction_into_the_real_folder_raises(self):
        link = sp.account('j') / 'Roaming' / 'Orbiters'
        subprocess.run(['cmd', '/c', 'mklink', '/J', str(link), str(self.real['roaming'])], capture_output=True, check=True)
        try:
            with self.assertRaises(sp.RealPath):
                sp.settings_file('j')
        finally:
            os.rmdir(link)

    def test_the_environment_handed_over(self):
        env = sp.environment('s', base={'PATH': 'x', 'APPDATA': str(self.real['roaming'])})
        self.assertEqual(env['PATH'], 'x')
        self.assertEqual(sp.environment_problems(env, 's'), [])
        bad = dict(env, APPDATA=str(self.real['roaming']), USERPROFILE=str(self.real['profile']))
        problems = ' | '.join(sp.environment_problems(bad, 's'))
        self.assertIn('APPDATA', problems)
        self.assertIn("owner's real home", problems)
        self.assertIn('ORBITERS_SETUP_SANDBOX unset', ' '.join(sp.environment_problems({}, 's')))


if __name__ == '__main__':
    unittest.main()
