"""Stand-in accounts stay small (2026-12-07: vr-sandbox grew from 3.6 to 28 GB in a day, 2.5 GB per account): the
translation models are hard links to one shared read-only copy, MCB's Data is never copied, and trim_account (preflight's
`post`) removes the app cache and MCB's Data, never through a junction, keeping settings and logs. Temp folders only."""
import os
import shutil
import stat
import subprocess
import unittest

import sandbox_testbase  # noqa: F401  first: every machine path into a temp folder
import sandbox

MODEL = 'translate/m2m100-test-int8.onnx'


def _writable_again(top):
    """Read-only shared models made deletable for the test base's cleanup. Never os.walk here: an account's
    Home\\.orbiters-build junction leads back into the root (an endless walk)."""
    for p in sandbox._files_no_links(top):
        try:os.chmod(p, stat.S_IWRITE | stat.S_IREAD)
        except OSError:pass


class AccountTrim(unittest.TestCase):
    def setUp(self):
        mcb = sandbox.ROAMING / 'Unity' / 'Editor-5.x' / 'Preferences' / 'MCB'
        (mcb / 'Data' / 'mesh-blobs-v1').mkdir(parents=True, exist_ok=True)
        (mcb / 'account.dat').write_text('signed in')
        (mcb / 'Data' / 'mesh-blobs-v1' / 'blob.bin').write_bytes(b'm' * 4096)
        (sandbox.ROAMING / 'Orbiters' / 'Desktop').mkdir(parents=True, exist_ok=True)
        (sandbox.ROAMING / 'Orbiters' / 'Desktop' / 'settings.json').write_text('{}')

    def tearDown(self):
        _writable_again(sandbox.ROOT)
        shutil.rmtree(sandbox.SHARED_MODELS, ignore_errors=True)   # each test starts without a shared copy

    def _app_ran(self, owner, model=b'w' * 10000):
        """An account as the app leaves it: a downloaded model, an app cache, a log, MCB's Data from an old controller."""
        account, _ = sandbox.app_account(owner)
        m = account / 'Local' / 'Orbiters' / 'Models' / MODEL
        if not m.exists():
            m.parent.mkdir(parents=True, exist_ok=True)
            m.write_bytes(model)
        cache = account / 'Local' / 'Orbiters' / 'Desktop' / 'cache' / 'worlds'
        cache.mkdir(parents=True, exist_ok=True)
        (cache / 'w.bin').write_bytes(b'c' * 5000)
        (account / 'Local' / 'Orbiters' / 'logs').mkdir(parents=True, exist_ok=True)
        (account / 'Local' / 'Orbiters' / 'logs' / 'app.log').write_text('flight record')
        data = account / 'Roaming' / 'Unity' / 'Editor-5.x' / 'Preferences' / 'MCB' / 'Data'
        data.mkdir(parents=True, exist_ok=True)
        (data / 'old.bin').write_bytes(b'd' * 3000)
        return account

    def test_mcb_data_is_never_copied_only_the_sign_in(self):
        account, _ = sandbox.app_account('mcb')
        mcb = account / 'Roaming' / 'Unity' / 'Editor-5.x' / 'Preferences' / 'MCB'
        self.assertEqual((mcb / 'account.dat').read_text(), 'signed in')
        self.assertFalse((mcb / 'Data').exists())

    def test_trim_shares_the_models_and_removes_the_bulk_keeping_settings_and_logs(self):
        a = self._app_ran('one')
        b = self._app_ran('two')
        ta = sandbox.trim_account(a)
        tb = sandbox.trim_account(b)
        self.assertEqual(ta['errors'] + tb['errors'], [])
        shared = sandbox.SHARED_MODELS / MODEL
        for account in (a, b):
            m = account / 'Local' / 'Orbiters' / 'Models' / MODEL
            self.assertTrue(os.path.samefile(m, shared))
            self.assertFalse((account / 'Local' / 'Orbiters' / 'Desktop' / 'cache').exists())
            self.assertFalse((account / 'Roaming' / 'Unity' / 'Editor-5.x' / 'Preferences' / 'MCB' / 'Data').exists())
            self.assertTrue((account / 'Roaming' / 'Unity' / 'Editor-5.x' / 'Preferences' / 'MCB' / 'account.dat').exists())
            self.assertEqual((account / 'Local' / 'Orbiters' / 'logs' / 'app.log').read_text(), 'flight record')
            self.assertTrue((account / 'Roaming' / 'Orbiters' / 'Desktop' / 'settings.json').exists())
        self.assertFalse(os.stat(shared).st_mode & stat.S_IWRITE)   # read-only, for every link
        self.assertEqual(ta['freed'], 5000 + 3000)                   # the first account's copy became the shared one
        self.assertEqual(tb['freed'], 10000 + 5000 + 3000)
        # a fresh account gets the models as links, no download
        fresh, _ = sandbox.app_account('three')
        self.assertTrue(os.path.samefile(fresh / 'Local' / 'Orbiters' / 'Models' / MODEL, shared))
        # deleting an account's link keeps the shared copy
        link = fresh / 'Local' / 'Orbiters' / 'Models' / MODEL
        os.chmod(link, stat.S_IWRITE)
        os.remove(link)
        self.assertTrue(shared.exists())
        os.chmod(shared, stat.S_IREAD)

    def test_a_different_model_file_is_left_alone(self):
        a = self._app_ran('same')
        b = self._app_ran('other', model=b'v' * 10000)   # another version, downloaded before any sharing
        sandbox.trim_account(a)
        sandbox.trim_account(b)
        m = b / 'Local' / 'Orbiters' / 'Models' / MODEL
        self.assertFalse(os.path.samefile(m, sandbox.SHARED_MODELS / MODEL))
        self.assertEqual(m.read_bytes(), b'v' * 10000)

    def test_a_junction_under_the_cache_refuses_the_removal_and_its_target_is_kept(self):
        a = self._app_ran('junction')
        target = sandbox.ROOT / 'precious'
        target.mkdir(parents=True, exist_ok=True)
        (target / 'keep.txt').write_text('keep')
        link = a / 'Local' / 'Orbiters' / 'Desktop' / 'cache' / 'through'
        subprocess.run(['cmd', '/c', 'mklink', '/J', str(link), str(target)], capture_output=True, check=True)
        t = sandbox.trim_account(a)
        self.assertTrue(any('link: refused' in e for e in t['errors']), t)
        self.assertEqual((target / 'keep.txt').read_text(), 'keep')
        self.assertTrue((a / 'Local' / 'Orbiters' / 'Desktop' / 'cache' / 'worlds' / 'w.bin').exists())
        os.rmdir(link)

    def test_the_accounts_own_junctions_are_never_entered(self):
        a = self._app_ran('links')
        sandbox.trim_account(a)
        self.assertTrue(sandbox._is_link(a / 'Home' / '.orbiters-build') or not (sandbox.HOME / '.orbiters-build').exists())


if __name__ == '__main__':
    unittest.main()
