"""Read-only check before asking for a VR sandbox turn (batch 1227). Prints `READY to ask for a turn` or `NOT READY: ...`.

    python turncheck.py [--launches N] [--exe <orbiters-desktop.exe under vr-sandbox>] [--avatar "SDK: M3 edge marks"]

It acquires nothing, starts nothing, writes nothing: it reads the sandbox journal, the launch budget, EAC's registry flag and
event log, the process list and files. `preflight.py pre` is NOT read-only (it seeds the stream's stand-in account through
sandbox.app_account before anything else), so this is the dry check to run first.

Exit 0 READY, 1 NOT READY. Warnings do not block; they name what a turn cannot do (e.g. respawn without its reference view).
"""
import argparse
import ctypes
import hashlib
import json
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import preflight as p  # noqa: E402
import standin_paths  # noqa: E402

sandbox = p.sandbox
RESERVE = 2   # launches kept in reserve each day (batch 1227 rule: 8 a day, two kept back for a failed start's retry)


def idle_minutes():
    class LASTINPUTINFO(ctypes.Structure):
        _fields_ = [('cbSize', ctypes.c_uint), ('dwTime', ctypes.c_uint)]
    info = LASTINPUTINFO(ctypes.sizeof(LASTINPUTINFO), 0)
    if not ctypes.windll.user32.GetLastInputInfo(ctypes.byref(info)):
        return None
    return (ctypes.windll.kernel32.GetTickCount() - info.dwTime) / 60000.0


def sha(path):
    try:
        return hashlib.sha256(Path(path).read_bytes()).hexdigest()[:12]
    except OSError:
        return None


def main(argv):
    ask = argparse.ArgumentParser()
    ask.add_argument('--launches', type=int, default=1, help='VRChat launches the turn may need (0 = use the running VRChat)')
    ask.add_argument('--exe', help='the test build the turn will start (must be under the sandbox root)')
    ask.add_argument('--avatar', default=p.DEFAULT_AVATAR)
    a = ask.parse_args(argv)
    block, warn = [], []

    # The code that restores the owner's app must strip the test switches (2026-12-16).
    src = Path(sandbox.__file__).read_text(encoding='utf-8')
    if 'env=installed_app_env()' not in src or 'def installed_app_env' not in src:
        block.append(f"{sandbox.__file__} restarts the installed app without installed_app_env(): test switches could leak")
    restorer = p.ROOT / 'restorer' / 'sandbox.py'
    if sha(restorer) != sha(sandbox.__file__):
        warn.append(f'restorer copy {restorer} differs from {sandbox.__file__} (restore_task refreshes it at the next session)')
    if p.PROFILE == 0:
        block.append('preflight.PROFILE is 0: profile 0 is the owner\'s VRChat account')

    # The shared session.
    st = p.status()
    holder = ((st or {}).get('lease') or {}).get('holder')
    print('session:', 'none' if not st else f"controller up, holder {holder.get('owner') if holder else 'nobody'}")
    procs = {q['name'].lower() for q in sandbox.processes()}
    vr_running = sorted(procs & {'vrchat.exe', 'vrserver.exe', 'vrmonitor.exe', 'vrcompositor.exe'})
    if not st and vr_running:
        block.append(f'{", ".join(vr_running)} running with no sandbox session: the owner (or another tool) is using VR')
    install, running = sandbox.installed_app_processes()
    print('installed app:', 'running' if running else 'not running', f'({install})')
    idle = idle_minutes()
    print('keyboard/mouse idle:', 'unknown' if idle is None else f'{idle:.0f} min')
    if idle is not None and idle < 10:
        warn.append(f'someone used this PC {idle:.0f} min ago: a turn stops and later restores the installed app; ask first')

    # EAC and the launch budget.
    if sandbox.eac_marked_for_deletion():
        block.append('EAC marked for deletion (DeleteFlag 1): every VRChat launch fails until a reboot')
    boot_budget, day_budget = sandbox.launch_budgets()
    since_boot = sandbox.eac_installs_since_boot()
    today = sandbox.sandbox_launches_today()
    print(f'EAC installs since boot: {since_boot} of {boot_budget}; sandbox launches today: {today} of {day_budget} ({RESERVE} kept back)')
    if a.launches:
        if since_boot is None:
            block.append('EAC install count unreadable (System event log)')
        elif since_boot + a.launches > boot_budget:
            block.append(f'boot budget: {since_boot} + {a.launches} > {boot_budget}')
        if today + a.launches > day_budget - RESERVE:
            block.append(f'day budget: {today} + {a.launches} > {day_budget} - {RESERVE} in reserve')

    # Files a turn needs.
    for f in (p.FILM_PROBE, p.ROOT / 'motion-probe.exe', p.ROOT / 'probe.exe', p.ROOT / 'driver' / 'driver.vrdrivermanifest'):
        if not Path(f).exists():
            block.append(f'missing {f}')
    short = a.avatar[len('SDK: '):] if a.avatar.startswith('SDK: ') else a.avatar
    vrca = standin_paths.vrchat_folder() / 'Avatars' / f'{short}.vrca'
    if not vrca.exists():
        block.append(f'Build & Test avatar file missing: {vrca} (build it with Build & Test first)')
    if a.exe:
        exe = Path(p.fix_path(a.exe)).resolve()
        if not exe.exists():
            block.append(f'--exe {exe} does not exist')
        elif p.ROOT.resolve() not in exe.parents:
            block.append(f'--exe must be under {p.ROOT}')
        elif not any(exe.parent.glob('onnxruntime*.dll')):
            warn.append(f'no onnxruntime*.dll beside {exe}: translations say "The text reader could not start"')
    for f, what in ((HERE / 'regress' / 'labels.json', 'test_dry.py (wear regression pictures)'),
                    (HERE / 'state' / 'spawn-view.jpg', 'pre --respawn / preflight.py respawn (spawn reference view)'),
                    (HERE / 'state' / 'board-view.jpg', 'board_view.py (translation board reference)')):
        if not f.exists():
            warn.append(f'{f.relative_to(HERE)} not recovered (pictures are not in transcripts): {what} cannot run until re-taken')
    settings = sandbox.SETTINGS
    print('steamvr.vrsettings:', settings, 'sha256', sha(settings))

    for w in warn:
        print('warning:', w)
    if block:
        print('NOT READY:', ' | '.join(block))
        return 1
    print('READY to ask for a turn (nothing was acquired or started)')
    return 0


if __name__ == '__main__':
    sys.stdout.reconfigure(encoding='utf-8', errors='replace')
    sys.exit(main(sys.argv[1:]))
