"""The ONLY way a sandbox harness script gets per-user paths for a stream (2026-12-07). Two sandbox paths wrote the owner's
real per-user files on 12-06: a test app on his real home (before the stand-in account), then a translation harness script
that wrote his real %APPDATA%\\Orbiters\\Desktop\\settings.json. Every home / APPDATA / LOCALAPPDATA / app data folder a
script needs comes from here: the stream's stand-in account under vr-sandbox\\accounts\\<stream> (the folders the sandbox's
test app uses, sandbox.app_account). A path that resolves into the owner's real per-user app folders raises RealPath.

The real folders are found by Windows' known-folder API, not by the environment (a script started with a stand-in
environment must still know what is real). Tests point REAL and ACCOUNTS at temp folders (see test_standin_paths.py).

Shared on purpose, read-only from scripts: VRChat's own folder (LocalLow\\VRChat\\VRChat: its logs, the Build & Test
avatars) via vrchat_folder(), and the sandbox's build tree (.orbiters-build) via build_root(). The controller (sandbox.py)
and repair-real-folder.py handle real files on purpose and do not use this module.
"""
import os
import re
from pathlib import Path

FOLDERS = {'USERPROFILE': 'Home', 'HOME': 'Home', 'APPDATA': 'Roaming', 'LOCALAPPDATA': 'Local', 'TEMP': 'Temp', 'TMP': 'Temp'}


class RealPath(RuntimeError):
    """A real per-user path was asked for, or an environment would hand one over."""


def _known_folder(guid):
    import ctypes
    from ctypes import wintypes
    class GUID(ctypes.Structure):
        _fields_ = [('a', wintypes.DWORD), ('b', wintypes.WORD), ('c', wintypes.WORD), ('d', ctypes.c_ubyte * 8)]
    h = guid.replace('-', '')
    g = GUID(int(h[0:8], 16), int(h[8:12], 16), int(h[12:16], 16), (ctypes.c_ubyte * 8)(*bytes.fromhex(h[16:])))
    out = ctypes.c_wchar_p()
    if ctypes.windll.shell32.SHGetKnownFolderPath(ctypes.byref(g), 0x4000, None, ctypes.byref(out)):   # KF_FLAG_DONT_VERIFY
        raise OSError(f'known folder {guid} unavailable')
    try:
        return Path(out.value)
    finally:
        ctypes.windll.ole32.CoTaskMemFree(out)


def _real():
    return {'profile': _known_folder('5E6C858F-0E22-4760-9AFE-EA3317B67173'),
            'roaming': _known_folder('3EB685DB-65F9-4CF6-A03A-E3EF65729F3D'),
            'local': _known_folder('F1B32785-6FBA-4FCF-9D55-7B8E7F157091'),
            'documents': _known_folder('FDD39AD0-238F-46AF-ADB4-6C85480369C7')}


REAL = _real()
ACCOUNTS = REAL['profile'] / '.orbiters-build' / 'vr-sandbox' / 'accounts'


def forbidden():
    """The owner's real per-user app folders: no stream ever gets a path under these."""
    r = REAL
    return [r['roaming'], r['profile'] / 'AppData' / 'Roaming', r['documents'] / 'Orbiters', r['profile'] / 'Documents' / 'Orbiters',
            r['profile'] / 'Orbiters'] + [p for base in {r['local'], r['profile'] / 'AppData' / 'Local'} if base.is_dir()
                                           for p in base.iterdir() if p.name.lower().startswith('orbiters')] + \
           [r['local'] / 'Orbiters', r['local'] / 'Programs' / 'Orbiters - N4N0']


def _resolved(p):
    try:
        return Path(os.path.realpath(p))
    except (OSError, ValueError):
        return Path(os.path.abspath(p))


def real_problem(path):
    """Why `path` is one of the owner's real per-user app paths, or None. Resolved first (a junction counts as its target)."""
    p = _resolved(path)
    for f in forbidden():
        f = _resolved(f)
        if p == f or f in p.parents:
            return f"{path} resolves to {p}, inside the owner's real {f}"
    if p == _resolved(REAL['profile']):
        return f"{path} is the owner's real home {p}"
    return None


def check(path):
    """`path` as a Path; RealPath when it is the owner's real per-user app data."""
    problem = real_problem(path)
    if problem:
        raise RealPath(problem)
    return Path(path)


def account(stream):
    """The stream's stand-in account (created; seeded only by the sandbox's app action, sandbox.app_account)."""
    a = ACCOUNTS / re.sub(r'[^A-Za-z0-9._-]', '_', stream)
    for sub in set(FOLDERS.values()) | {'Documents'}:
        (a / sub).mkdir(parents=True, exist_ok=True)
    return check(a)


def home(stream):
    return check(account(stream) / 'Home')


def roaming(stream):
    return check(account(stream) / 'Roaming')


def local(stream):
    return check(account(stream) / 'Local')


def app_data(stream):
    """The app's settings folder for that stream (what is %APPDATA%\\Orbiters\\Desktop for the owner)."""
    return check(roaming(stream) / 'Orbiters' / 'Desktop')


def app_local(stream):
    """The app's local folder for that stream (%LOCALAPPDATA%\\Orbiters for the owner)."""
    return check(local(stream) / 'Orbiters')


def settings_file(stream):
    return check(app_data(stream) / 'settings.json')


def environment(stream, base=None):
    """`base` (default os.environ) with the stream's stand-in account in every per-user variable; RealPath when the result
    would still point at the owner's real home."""
    a = account(stream)
    env = dict(os.environ if base is None else base)
    env['ORBITERS_SETUP_SANDBOX'] = str(a)
    env.update({name: str(a / sub) for name, sub in FOLDERS.items()})
    problems = environment_problems(env, stream)
    if problems:
        raise RealPath('; '.join(problems))
    return env


def environment_problems(env, stream):
    """What in `env` (a child's environment) still points outside the stream's stand-in account or at real app data."""
    want = _resolved(account(stream))
    out = []
    for name in ('ORBITERS_SETUP_SANDBOX',) + tuple(FOLDERS):
        value = env.get(name)
        if not value:
            out.append(f'{name} unset')
            continue
        p = _resolved(value)
        if p != want and want not in p.parents:
            out.append(f'{name}={value} is not inside the stand-in account {want}')
        problem = real_problem(value)
        if problem:
            out.append(f'{name}: {problem}')
    return out


def vrchat_folder():
    """VRChat's own data folder (logs, Build & Test avatars): shared with the sandbox's VRChat, READ ONLY for scripts."""
    return REAL['profile'] / 'AppData' / 'LocalLow' / 'VRChat' / 'VRChat'


def build_root():
    """The sandbox's build tree (.orbiters-build): the harness's own files, not the owner's app data."""
    return REAL['profile'] / '.orbiters-build'
