"""Developer SteamVR session controller; never installed with Orbiters.

Shared session (default, see bridge/docs/vr-sandbox.md):
python sandbox.py acquire --owner vr1113b/shell [--app EXE] [--render 2112x2304|default] [--cold] [--wait 3600]
python sandbox.py call --owner vr1113b/shell '{"action":"pose", "device":"head", "position":[0,1.6,0]}'
python sandbox.py release --owner vr1113b/shell
python sandbox.py status | yield | restore
"""
import ctypes as C
import hashlib
import http.server
import json
import math
import mmap
import os
import re
from pathlib import Path
import secrets
import shutil
import socket
import stat
import struct
import subprocess
import sys
import threading
import time
import urllib.request
import psutil
import queue
sys.path.insert(0, str(Path(__file__).parent))
import client_configs
import restore_task
import lease
import vrchat_life

def machine_base():
    """Tests only: ORBITERS_VR_SANDBOX_TEST_BASE moves every machine path (home, AppData, Steam, the sandbox root) into one
    folder, so that no test can reach the owner's real SteamVR files or state. Honoured only inside the temp directory."""
    import tempfile
    value=os.environ.get('ORBITERS_VR_SANDBOX_TEST_BASE')
    if not value:return None
    base=Path(value).resolve()
    if not base.is_relative_to(Path(tempfile.gettempdir()).resolve()):
        raise SystemExit('ORBITERS_VR_SANDBOX_TEST_BASE must be inside the temp directory: '+str(base))
    return base

BASE = machine_base()
HOME = BASE/'home' if BASE else Path(os.environ['USERPROFILE'])
LOCAL = BASE/'local' if BASE else Path(os.environ['LOCALAPPDATA'])
ROAMING = BASE/'roaming' if BASE else Path(os.environ['APPDATA'])
ROOT = HOME / '.orbiters-build/vr-sandbox'
LOCK = ROOT / 'steamvr.lock'
JOURNAL = ROOT / 'session.json'
LEASES = ROOT / 'leases'          # <owner>.json: that agent's turn token (written by the controller on grant)
STATE = ROOT / 'shared-session.json'  # public view of the shared session: holder, waiters, render, VRChat, history
YIELD = ROOT / 'YIELD'            # created by `sandbox.py yield` (or by hand): the owner wants SteamVR now
RENDER = ROOT / 'render-target.txt'
EAC_LOG = ROOT / 'eac-log.jsonl'
ORPHAN_LOG = ROOT / 'orphan.log'          # one dated line whenever a dead session's restore is tried and refused or done
MARKER = ROOT / 'RESTORE-NEEDED.txt'      # exists exactly while a session whose controller is gone is not restored
DEFAULT_RENDER = [1080, 1200]
HEADSET_HOLD_S = 10               # a Virtual Desktop headset connection must last this long before the session yields
NOT_A_HEADSET_PORTS = {80, 443, 1900, 5000}   # the streamer's web/UPnP calls to the router (2026-12-07 false yield)
NEUTRAL_POSES = ([0, 1.65, 0], [-.25, 1.2, -.35], [.25, 1.2, -.35])
STEAM = BASE/'steam' if BASE else Path('C:/Program Files (x86)/Steam')
RUNTIME = STEAM / 'steamapps/common/SteamVR'
PATHS = LOCAL / 'openvr/openvrpaths.vrpath'
SETTINGS = STEAM / 'config/steamvr.vrsettings'
NAMES = {'vrserver.exe', 'vrmonitor.exe', 'vrcompositor.exe', 'vrstartup.exe',
         'vrdashboard.exe', 'vrwebhelper.exe', 'vrprismhost.exe', 'vrchat.exe'}
PORT = 52912

class Device(C.Structure):
    _fields_ = [('p', C.c_double * 3), ('q', C.c_double * 4), ('inputs', C.c_float * 20)]
class Shared(C.Structure):
    _fields_ = [('magic', C.c_uint32), ('version', C.c_uint32), ('owner', C.c_uint32),
                ('reserved', C.c_uint32), ('devices', Device * 3)]
assert C.sizeof(Device) == 136 and C.sizeof(Shared) == 424
kernel = C.WinDLL('kernel32', use_last_error=True)
kernel.CreateMutexW.argtypes = [C.c_void_p, C.c_bool, C.c_wchar_p]
kernel.CreateMutexW.restype = C.c_void_p
kernel.WaitForSingleObject.argtypes = [C.c_void_p, C.c_uint32]
kernel.ReleaseMutex.argtypes = [C.c_void_p]
kernel.CloseHandle.argtypes = [C.c_void_p]
kernel.OpenProcess.argtypes = [C.c_uint32,C.c_bool,C.c_uint32]
kernel.OpenProcess.restype = C.c_void_p

def process_exited(pid):
    handle=kernel.OpenProcess(0x100000,False,pid)
    if not handle:return C.get_last_error()==87
    try:return kernel.WaitForSingleObject(handle,0)==0
    finally:kernel.CloseHandle(handle)

def terminate_dead_helper(p):
    # Only called for an exact journal-owned identity after the normal wait.
    result=subprocess.run(['taskkill','/PID',str(p.pid),'/F'],capture_output=True,text=True,timeout=10,creationflags=subprocess.CREATE_NO_WINDOW)
    return 'There is no running instance of the task' in result.stderr

def unit_rotation(values):
    norm=math.sqrt(sum(x*x for x in values))
    if norm<1e-8:raise ValueError('zero quaternion')
    q=[x/norm for x in values]
    # A literal zero W at a half-turn makes VRChat's native hand/camera snap,
    # while cos(pi/2) at the same orientation does not (live matrix-b4/b5).
    # Use the continuous trigonometric representation. The angular change is
    # below double precision at this orientation; the driver remains dev-only.
    if q[0]==0:q[0]=math.cos(math.pi/2)
    return q

class ProcessEntry(C.Structure):
    _fields_=[('size',C.c_uint32),('usage',C.c_uint32),('pid',C.c_uint32),('heap',C.c_size_t),('module',C.c_uint32),('threads',C.c_uint32),('parent',C.c_uint32),('priority',C.c_int32),('flags',C.c_uint32),('name',C.c_wchar*260)]
kernel.CreateToolhelp32Snapshot.argtypes=[C.c_uint32,C.c_uint32]
kernel.CreateToolhelp32Snapshot.restype=C.c_void_p
kernel.Process32FirstW.argtypes=[C.c_void_p,C.POINTER(ProcessEntry)]
kernel.Process32NextW.argtypes=[C.c_void_p,C.POINTER(ProcessEntry)]

def process_names():
    # Enumerate names natively before asking psutil for identities. Querying
    # every Windows process individually stalls each bridge request for seconds.
    handle=kernel.CreateToolhelp32Snapshot(2,0)
    if handle in (None,C.c_void_p(-1).value):raise C.WinError(C.get_last_error())
    try:
        entry=ProcessEntry();entry.size=C.sizeof(entry)
        if not kernel.Process32FirstW(handle,C.byref(entry)):raise C.WinError(C.get_last_error())
        result=[]
        while True:
            result.append((entry.pid,entry.name))
            if not kernel.Process32NextW(handle,C.byref(entry)):
                error=C.get_last_error()
                if error!=18:raise C.WinError(error)
                return result
    finally:kernel.CloseHandle(handle)

# ---- EAC launch guard (2026-12-06) ----------------------------------------------------------------------------------
# EAC deletes and reinstalls its driver service (event 7045) at every VRChat launch; after enough of them Windows keeps
# the service marked for deletion (DeleteFlag 1) and every launch fails 30005 until a reboot. 2026-12-06: set right after
# the 34th install since the 12-03 boot (a cold restart at 18:24 closed VRChat; 14 sandbox launches that day). 11-15: after
# ~40 bridge launches in a morning. The only lever is the number of launches, so they are budgeted per boot and per day.
LAUNCH_BUDGET_BOOT=20   # EAC driver installs since Windows started (all launches: the sandbox's, the bridge's, the owner's)
LAUNCH_BUDGET_DAY=8     # this sandbox's own VRChat launches per calendar day (eac-log.jsonl)
# The orchestrator's own numbers (2026-12-12), read at every check: ROOT/launch-budget.json, e.g.
#   {"day": 10, "date": "2026-12-13", "why": "four streams after the reboot"}
# "day" replaces LAUNCH_BUDGET_DAY; "boot" may LOWER LAUNCH_BUDGET_BOOT, never raise it (34 installs set DeleteFlag);
# with "date" the file counts only on that local date (the defaults again the next day). An unreadable file: the defaults.
LAUNCH_BUDGET_FILE=ROOT/'launch-budget.json'

def launch_budgets(path=None,today=None):
    """(boot, day) budgets: the defaults, or the orchestrator's launch-budget.json where it applies today."""
    boot,day=LAUNCH_BUDGET_BOOT,LAUNCH_BUDGET_DAY
    try:wanted=json.loads(Path(path or LAUNCH_BUDGET_FILE).read_text(encoding='utf-8'))
    except (OSError,ValueError):return boot,day
    if not isinstance(wanted,dict):return boot,day
    if wanted.get('date') and wanted['date']!=(today or time.strftime('%Y-%m-%d')):return boot,day
    if isinstance(wanted.get('day'),int) and 0<=wanted['day']<=LAUNCH_BUDGET_BOOT:day=wanted['day']
    if isinstance(wanted.get('boot'),int) and 0<=wanted['boot']<LAUNCH_BUDGET_BOOT:boot=wanted['boot']
    return boot,day

class EacBlocked(RuntimeError):
    """No VRChat can start (EAC marked for deletion, or the launch budget spent): nothing is started."""

def eac_marked_for_deletion():
    """EAC's driver service is marked for deletion (HKLM ... EasyAntiCheat_EOSSys DeleteFlag 1, read only). Tests (a test
    base) never read the machine's: False unless patched."""
    if BASE:return False
    import winreg
    try:
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,r'SYSTEM\CurrentControlSet\Services\EasyAntiCheat_EOSSys') as key:
            return winreg.QueryValueEx(key,'DeleteFlag')[0]==1
    except OSError:return False

def eac_installs_since_boot():
    """EAC driver-service installs (System event 7045) since Windows started, or None when the log cannot be read (tests: 0)."""
    if BASE:return 0
    import subprocess
    boot=time.strftime('%Y-%m-%dT%H:%M:%S',time.gmtime(psutil.boot_time()))
    query=f"*[System[(EventID=7045) and TimeCreated[@SystemTime>='{boot}.000Z']]]"
    try:
        result=subprocess.run(['wevtutil','qe','System','/q:'+query,'/f:text','/c:500'],capture_output=True,text=True,timeout=20,
                              creationflags=subprocess.CREATE_NO_WINDOW)
    except (OSError,subprocess.TimeoutExpired):return None
    if result.returncode:return None
    return result.stdout.count('EasyAntiCheat_EOSSys')

def sandbox_launches_today(path=None,since=None):
    """This sandbox's VRChat launches today since Windows started (a reboot clears what the count protects against)."""
    now=time.localtime()
    since=max(since if since is not None else (0 if BASE else psutil.boot_time()),
              time.mktime((now.tm_year,now.tm_mon,now.tm_mday,0,0,0,0,0,-1)))
    n=0
    try:
        with open(path or EAC_LOG,encoding='utf-8',errors='replace') as f:
            for line in f:
                if '"vrchat_launch"' not in line:continue
                try:t=json.loads(line).get('t',0)
                except ValueError:continue
                if t>=since:n+=1
    except OSError:pass
    return n

def launch_refusal(launches=1):
    """Why `launches` more VRChat launches must not happen now, or None."""
    if eac_marked_for_deletion():
        return 'EAC marked for deletion (DeleteFlag 1): reboot needed; every VRChat launch would fail 30005. Nothing was started.'
    budget_boot,budget_day=launch_budgets()
    since_boot=eac_installs_since_boot()
    if since_boot is not None and since_boot+launches>budget_boot:
        return (f'launch budget spent: {since_boot} EAC driver installs since Windows started (budget {budget_boot}; '
                'the flag set after 34 on 2026-12-06). Use the running VRChat; a reboot resets the count.')
    today=sandbox_launches_today()
    if today+launches>budget_day:
        return (f'launch budget spent: {today} sandbox VRChat launches today (budget {budget_day}; the orchestrator sets it in '
                f'{LAUNCH_BUDGET_FILE}). Use the running VRChat.')
    return None

# ---- the test app's stand-in account (2026-12-06) -------------------------------------------------------------------
# A test app used to run on the owner's own account folders: a 17.6 cm camera misreading made in the sandbox became the
# value his app used (layout agent, CAMERA-LAYOUT.md round 3b). Every app the sandbox starts now runs on a stand-in account
# per turn owner, ROOT/accounts/<owner>: ORBITERS_SETUP_SANDBOX (orbiters_home: every account folder the app asks for) and
# the environment's folder variables point into it. The app's own `--sandbox` cannot be used: a sandboxed service refuses
# to start beside VRChat or SteamVR and starts no overlay. Not moved (shared, not the owner's Orbiters data): the registry
# (VRChat's settings are read there; the app's runtime writes are its notification and booster keys: watched, see
# real_watch), and links to shared folders the app must reach: VRChat's logs and OSC config (LocalLow\VRChat), the
# sandbox's own build folder (Home\.orbiters-build); openvr's paths file is a private copy. The account is seeded with copies (the owner's files are read, never
# written): Roaming\Orbiters, Local\Orbiters without its big caches, and the sign-in (Roaming\Unity\Editor-5.x\Preferences\MCB),
# the sign-in copied fresh at every start.
ACCOUNTS=ROOT/'accounts'
ACCOUNT_FOLDERS={'USERPROFILE':'Home','HOME':'Home','APPDATA':'Roaming','LOCALAPPDATA':'Local','TEMP':'Temp','TMP':'Temp'}
# openvr_api finds its paths file under %USERPROFILE%\AppData\Local (live 19:21: "Unable to read VR Path Registry from
# ...\Home\AppData\Local\openvr", SteamVR error 110), so the links are under Home\AppData too.
ACCOUNT_LINKS=(('LocalLow/VRChat',HOME/'AppData/LocalLow/VRChat'),('Home/AppData/LocalLow/VRChat',HOME/'AppData/LocalLow/VRChat'),
               ('Home/.orbiters-build',HOME/'.orbiters-build'))
# Not a link since the real-folder audit (REAL-FOLDER-AUDIT.md hole 3): a private copy of the paths file, refreshed at every
# start (same runtime and config: the app's SteamVR is the session's), so that Smooth Tracking's driver list edits stay here.
ACCOUNT_OPENVR=('Local/openvr','Home/AppData/Local/openvr')
SEED_SKIP_LOCAL={'models','unitycache','logs','logger','vpm','vpmlistings','menu-reports','package-icons','project-pictures',
                 'avatar-thumbnails','world-thumbnails','mixer','painterlink'}

def real_orbiters_folders():
    """The owner's own per-user Orbiters folders (what a test must never write)."""
    return [ROAMING/'Orbiters',LOCAL/'Orbiters',HOME/'Documents'/'Orbiters',HOME/'Orbiters']

def _junction(link,target):
    if link.exists() or link.is_symlink() or not target.exists():return
    link.parent.mkdir(parents=True,exist_ok=True)
    import subprocess
    subprocess.run(['cmd','/c','mklink','/J',str(link),str(target)],capture_output=True,creationflags=subprocess.CREATE_NO_WINDOW,check=True)

def _seed_tree(source,dest,skip=()):
    if not source.is_dir():return
    for item in source.iterdir():
        if item.name.lower() in skip or item.name.lower().startswith('unity-folders') or item.suffix.lower()=='.tmp':continue
        # The owner's VRChat sign-in is never copied (2026-12-14: a test app seeded from an account folder was signed in as him
        # with his friends list). A stand-in app starts signed out of VRChat.
        if item.name.lower().startswith('vrchat-session'):continue
        target=dest/item.name
        try:
            if item.is_dir():
                if item.name.lower()=='cache' and source.name.lower()=='desktop':continue   # Local\Orbiters\Desktop\cache: 0.9 GB
                shutil.copytree(item,target,dirs_exist_ok=True)
            else:
                target.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(item,target)
        except OSError:pass   # a file in use is left out; the app makes its own

def _is_link(path):
    try:return bool(os.lstat(path).st_file_attributes&stat.FILE_ATTRIBUTE_REPARSE_POINT)
    except (OSError,AttributeError):return False

def _private_openvr(folder):
    """`folder` as a private copy of openvr's paths file: an older account's link is removed (the link only: rmdir of a
    junction never touches its target), the file copied fresh."""
    if _is_link(folder):os.rmdir(folder)
    folder.mkdir(parents=True,exist_ok=True)
    try:data=(LOCAL/'openvr'/'openvrpaths.vrpath').read_bytes()
    except OSError:return
    (folder/'openvrpaths.vrpath').write_bytes(data)

def _account_settings(account):
    return account/'Roaming'/'Orbiters'/'Desktop'/'settings.json'

def settle_account(account):
    """The seeded settings made safe at every start (REAL-FOLDER-AUDIT.md holes 4 and the booster): the copied absolute
    destinations (the owner's Documents\\Orbiters, his picture folders) point into the account or go, and the FPS booster
    is Off (a test turn applied its SteamVR resolution 0.85 to the live headset settings)."""
    path=_account_settings(account)
    try:settings=json.loads(path.read_text(encoding='utf-8'))
    except (OSError,ValueError):return   # none yet: the app's defaults are the account's folders and the booster Off
    if not isinstance(settings,dict):return
    documents=account/'Documents'/'Orbiters'
    want={'sessions_dir':str(documents/'Sessions'),'raw_captures_dir':str(documents/'Raw captures'),
          'picture_folders':[p for p in settings.get('picture_folders') or [] if isinstance(p,str) and _inside(p,[account])]}
    booster=dict(settings.get('booster')) if isinstance(settings.get('booster'),dict) else {}
    booster['level']='off';want['booster']=booster
    # Quick video recordings (settings.video.dir, new on 2026-12-09): the seeded copy named the owner's Documents\Orbiters\Videos.
    if isinstance(settings.get('video'),dict):
        video=dict(settings['video']);video['dir']=str(documents/'Videos');want['video']=video
    # Programs started with VR (2026-12-22: the seeded copy named a tool of the owner's; the preflight then refused the app, a launch lost).
    start=settings.get('vr_start')
    if isinstance(start,dict) and isinstance(start.get('tools'),list):
        want['vr_start']={**start,'tools':[t for t in start['tools'] if isinstance(t,dict) and _inside(t.get('path') or '',[account])]}
    if all(settings.get(k)==v for k,v in want.items()):return
    settings.update(want)
    atomic_json(path,settings)

def _inside(text,roots):
    try:p=Path(text).resolve()
    except (OSError,ValueError):return False
    return any(p.is_relative_to(Path(r).resolve()) for r in roots)

def account_settings_problem(account):
    """Why the account's settings could still send the app to the owner's real folders, or None: an absolute path outside
    the account (and the sandbox's build folder), or a booster that is not Off."""
    try:settings=json.loads(_account_settings(account).read_text(encoding='utf-8'))
    except OSError:return None
    except ValueError as error:return f'its settings are unreadable ({error})'
    if ((settings.get('booster') or {}).get('level') or 'off')!='off':return 'its FPS booster is not Off'
    allowed=[account,HOME/'.orbiters-build',Path(os.environ.get('ProgramFiles',r'C:\Program Files')),
             Path(os.environ.get('ProgramFiles(x86)',r'C:\Program Files (x86)'))]
    def walk(o,at):
        if isinstance(o,dict):
            for k,v in o.items():yield from walk(v,f'{at}.{k}')
        elif isinstance(o,list):
            for i,v in enumerate(o):yield from walk(v,f'{at}[{i}]')
        elif isinstance(o,str) and re.match(r'^([A-Za-z]:[\\/]|\\\\|//)',o) and not _inside(o,allowed):yield at,o
    for at,value in walk(settings,'settings'):return f'{at} is {value}, outside its account'
    return None

def _seed_files(source,dest):
    """`source`'s top-level files copied into `dest` (its subfolders left out)."""
    if not source.is_dir():return
    dest.mkdir(parents=True,exist_ok=True)
    for item in source.iterdir():
        if item.is_file() and item.suffix.lower()!='.tmp':
            try:shutil.copy2(item,dest/item.name)
            except OSError:pass

# ---- one shared copy of the re-creatable bulk (2026-12-07) -----------------------------------------------------------
# Each account held its own 0.7 GB of translation models (Local\Orbiters\Models, downloaded by the app) and grew a 1 GB app
# cache (Local\Orbiters\Desktop\cache) and a copy of MCB's Data: vr-sandbox went from 3.6 to 28 GB in a day. The models are
# now HARD LINKS to one read-only copy in SHARED_MODELS (hard links, not a junction: a recursive delete of an account removes
# its names only, never the shared copy). `trim_account` (preflight's `post` unless --keep) adopts new model files into it
# and removes the cache and MCB's Data; settings, logs, flight records and everything else stay.
SHARED_MODELS=ROOT/'shared'/'Models'
TRIM_FOLDERS=('Local/Orbiters/Desktop/cache','Roaming/Unity/Editor-5.x/Preferences/MCB/Data')

def account_folder(owner):
    return ACCOUNTS/re.sub(r'[^A-Za-z0-9._-]','_',owner)

def _same_bytes(a,b):
    if a.stat().st_size!=b.stat().st_size:return False
    def digest(p):
        h=hashlib.sha256()
        with open(p,'rb') as f:
            for chunk in iter(lambda:f.read(1<<20),b''):h.update(chunk)
        return h.digest()
    return digest(a)==digest(b)

def _files_no_links(top):
    """Every file under `top`, never entering a junction or link (raises if `top` itself is one)."""
    if _is_link(top):raise OSError(f'{top} is a link: refused')
    for dirpath,dirnames,filenames in os.walk(top):
        dirnames[:]=[d for d in dirnames if not _is_link(Path(dirpath)/d)]
        for name in filenames:
            p=Path(dirpath)/name
            if not _is_link(p):yield p

def share_models(account):
    """The account's model files become hard links to SHARED_MODELS: a file the shared copy lacks is adopted into it, an
    identical copy replaced by a link (a different one is left alone), and shared files the account lacks are linked in.
    The shared files are read-only (the attribute is the file's, so every link has it). Returns bytes freed."""
    models=account/'Local'/'Orbiters'/'Models'
    if any(_is_link(p) for p in (account,account/'Local',account/'Local'/'Orbiters',models)):return 0
    freed=0
    if models.is_dir():
        for p in list(_files_no_links(models)):
            if p.suffix.lower() in ('.tmp','.part') or p.name.endswith('.download'):continue
            shared=SHARED_MODELS/p.relative_to(models)
            if not shared.exists():
                shared.parent.mkdir(parents=True,exist_ok=True)
                os.link(p,shared);os.chmod(shared,stat.S_IREAD)
            elif not os.path.samefile(p,shared) and _same_bytes(p,shared):
                size=p.stat().st_size
                tmp=p.with_name(p.name+'.share-tmp')
                if tmp.exists():tmp.unlink()
                os.link(shared,tmp);os.replace(tmp,p);freed+=size
    if SHARED_MODELS.is_dir():
        for shared in _files_no_links(SHARED_MODELS):
            if os.stat(shared).st_mode&stat.S_IWRITE:os.chmod(shared,stat.S_IREAD)
            p=models/shared.relative_to(SHARED_MODELS)
            if not p.exists():
                p.parent.mkdir(parents=True,exist_ok=True);os.link(shared,p)
    return freed

def _remove_tree(path):
    """`path` removed, refused when a junction or link is anywhere under it (the account holds junctions to LocalLow\\VRChat
    and .orbiters-build). Returns bytes freed."""
    if not path.exists():return 0
    if _is_link(path):raise OSError(f'{path} is a link: refused')
    size=0
    for dirpath,dirnames,filenames in os.walk(path):
        for name in dirnames+filenames:
            if _is_link(Path(dirpath)/name):raise OSError(f'{Path(dirpath)/name} is a link: refused')
        for name in filenames:
            try:size+=(Path(dirpath)/name).stat().st_size
            except OSError:pass
    shutil.rmtree(path)
    return size

def trim_account(account):
    """The account's re-creatable bulk freed (models shared, app cache and MCB's Data removed); the rest kept. Call only
    when no app runs on it. Returns {'freed': bytes, 'errors': [...]}."""
    out={'freed':0,'errors':[]}
    try:out['freed']+=share_models(account)
    except OSError as error:out['errors'].append(f'models: {error}')
    for rel in TRIM_FOLDERS:
        try:out['freed']+=_remove_tree(account/rel)
        except OSError as error:out['errors'].append(f'{rel}: {error}')
    return out

def app_account(owner):
    """The stand-in account of `owner`'s test apps, made and seeded on first use: (folder, environment additions)."""
    account=account_folder(owner)
    fresh=not (account/'seeded').exists()
    for sub in set(ACCOUNT_FOLDERS.values())|{'Documents','Pictures','LocalLow'}:(account/sub).mkdir(parents=True,exist_ok=True)
    for link,target in ACCOUNT_LINKS:_junction(account/link,target)
    for sub in ACCOUNT_OPENVR:_private_openvr(account/sub)
    if fresh:
        _seed_tree(ROAMING/'Orbiters',account/'Roaming'/'Orbiters')
        _seed_tree(LOCAL/'Orbiters',account/'Local'/'Orbiters',SEED_SKIP_LOCAL)
        (account/'seeded').write_text(time.strftime('%Y-%m-%d %H:%M:%S'))
    settle_account(account)
    # The sign-in only: MCB's own top files (account.dat, account_dev.dat). Its Data folder (the Unity tool's mesh blobs,
    # 0.8-2.9 GB, never read by the app) was copied at every start until 2026-12-07.
    _seed_files(ROAMING/'Unity'/'Editor-5.x'/'Preferences'/'MCB',account/'Roaming'/'Unity'/'Editor-5.x'/'Preferences'/'MCB')
    try:share_models(account)
    except OSError:pass   # the app downloads what it lacks; never a reason to refuse a start
    env={'ORBITERS_SETUP_SANDBOX':str(account)}
    env.update({name:str(account/sub) for name,sub in ACCOUNT_FOLDERS.items()})
    return account,env

# What the folder variables cannot move (REAL-FOLDER-AUDIT.md holes 1-3): the registry (the app also reads VRChat's settings
# there, so a private hive is no answer for a live run) and SteamVR's own settings (changed through SteamVR). Watched instead:
# real_watch() when the app has started, real_changes() later, and the preflight refuses on any change. The owner's installed
# app is stopped for the whole session, so a write to his files after the test app started is the test's.
REAL_WATCH_FILES=('Local/Orbiters/camera-panel-fit.json','Local/Orbiters/camera-panel-fit-vr-sandbox.json',
                  'Local/Orbiters/avatars-worn.json','Local/Orbiters/avatars-worn-history.json',
                  'Local/Orbiters/vrchat-link-asked.json','Local/Orbiters/booster/journal.json',
                  'Roaming/Orbiters/Desktop/visited-worlds.json','Roaming/Orbiters/Desktop/video-history.json',
                  'Roaming/Orbiters/Desktop/settings.json','Roaming/Orbiters/Desktop/vr-audio.json',
                  'Roaming/Orbiters/Desktop/avatar-states.json','Roaming/Orbiters/Desktop/notification-icon.png',
                  'Roaming/Orbiters/Desktop/orbiters-n4n0.vrmanifest')
REAL_WATCH_KEYS=((r'Software\Microsoft\Windows\CurrentVersion\Run','Orbiters - N4N0'),
                 (r'Software\Microsoft\Windows\CurrentVersion\RunOnce','OrbitersBoosterRestore'),
                 (r'Software\Microsoft\Windows\CurrentVersion\RunOnce','OrbitersN4N0UpdateRetry'),
                 (r'Software\Microsoft\Windows\CurrentVersion\RunOnce','OrbitersN4N0Recover'),
                 (r'Software\Classes\AppUserModelId\Orbiters.N4N0',None))   # None: every value of the key

def _real_file(name):
    top,rest=name.split('/',1)
    return {'Local':LOCAL,'Roaming':ROAMING}[top]/rest

def _registry_value(key,name):
    if BASE:return None   # tests never read the machine's registry
    import winreg
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER,key) as k:
            if name is not None:return repr(winreg.QueryValueEx(k,name))
            values=[];i=0
            while True:
                try:values.append(repr(winreg.EnumValue(k,i)));i+=1
                except OSError:return ';'.join(values)
    except OSError:return None

def real_watch():
    """The owner's state a test app must leave alone: {name: value}. Files by modification time, registry values, SteamVR's
    resolution scale and openvr's driver list by value."""
    watch={}
    for name in REAL_WATCH_FILES:
        try:watch[name]=_real_file(name).stat().st_mtime
        except OSError:watch[name]=None
    for key,value in REAL_WATCH_KEYS:watch[f'HKCU\\{key}\\{value or "*"}']=_registry_value(key,value)
    try:watch['steamvr.supersampleScale']=repr((json.loads(SETTINGS.read_text(encoding='utf-8-sig')).get('steamvr') or {}).get('supersampleScale'))
    except (OSError,ValueError):watch['steamvr.supersampleScale']=None
    try:watch['openvrpaths external_drivers']=repr(json.loads((LOCAL/'openvr'/'openvrpaths.vrpath').read_text(encoding='utf-8-sig')).get('external_drivers'))
    except (OSError,ValueError):watch['openvrpaths external_drivers']=None
    return watch

def real_changes(before,since):
    """What changed of real_watch()'s `before`: a value that differs, a file that appeared, went, or was written after `since`
    (the test app's start, epoch seconds)."""
    now=real_watch();changed=[]
    for name,was in before.items():
        is_=now.get(name)
        if name in REAL_WATCH_FILES:
            if (was is None)!=(is_ is None) or (is_ is not None and is_>since):changed.append(name)
        elif is_!=was:changed.append(name)
    return changed

def app_account_problem(pid,account):
    """Why the running test app is not on its stand-in account, or None: its environment (read from the process) must name
    the account, its settings must send it nowhere outside (account_settings_problem), its openvr paths file must be its
    own copy, and none of its open files may lie in the owner's own Orbiters folders."""
    try:
        process=psutil.Process(pid);env=process.environ()
    except (psutil.Error,OSError) as error:return f'the app (pid {pid}) cannot be inspected: {error}'
    want=Path(account).resolve()
    for name in ('ORBITERS_SETUP_SANDBOX',)+tuple(ACCOUNT_FOLDERS):
        value=env.get(name)
        if not value or not Path(value).resolve().is_relative_to(want):
            return f'the app resolves {name} to {value or "nothing"}, not its stand-in account {want}'
    problem=account_settings_problem(Path(account))
    if problem:return problem
    for sub in ACCOUNT_OPENVR:
        if _is_link(Path(account)/sub):return f"its {sub} is a link to the owner's real openvr folder, not a private copy"
    real=[p.resolve() for p in real_orbiters_folders()]
    try:files=[Path(f.path).resolve() for f in process.open_files()]
    except (psutil.Error,OSError):files=[]
    for f in files:
        if any(f.is_relative_to(r) for r in real):return f"the app has the owner's own file open: {f}"
    return None

ABANDONED_PROBES=[]

def run_probe(command,timeout=30):
    """probe.exe with a HARD bound. subprocess.run(timeout=) is not one: after its kill it waits for the child and its pipes
    without a limit, and on 2026-12-06 17:23:51-17:26:26 a capture probe stuck on SteamVR's compositor (which hit its watchdog
    and aborted at 17:24:38) held the single-threaded controller for 2.5 min, so every client timed out. Here the output goes to
    files, the probe is killed at `timeout` and abandoned (pid kept in ABANDONED_PROBES) if it is still there 3 s later."""
    import subprocess,tempfile
    with tempfile.TemporaryFile() as out,tempfile.TemporaryFile() as err:
        child=subprocess.Popen(command,stdout=out,stderr=err,creationflags=subprocess.CREATE_NO_WINDOW)
        try:code=child.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            child.kill()
            try:child.wait(timeout=3)
            except subprocess.TimeoutExpired:ABANDONED_PROBES.append(child.pid)
            raise RuntimeError(f'{Path(command[0]).name} {command[1]} did not finish in {timeout} s (killed'
                               f'{"" if child.returncode is not None else ", still exiting: abandoned"}); SteamVR\'s compositor may have '
                               'hung: look for "Failed Watchdog" in Steam\\logs\\vrcompositor.txt')
        out.seek(0);err.seek(0)
        return subprocess.CompletedProcess(command,code,out.read().decode('utf-8','replace'),err.read().decode('utf-8','replace'))

_THREADS=[0.0,{}]

def thread_counts(max_age=.5):
    """{pid: thread count} from one Toolhelp snapshot (~50 ms for ~600 processes), reused for max_age seconds. psutil's
    status() and num_threads() each query the whole system's process table: process_dead() asked both for every journal
    process, ~120 ms each, 1.4-1.7 s per record() every 2 s on the single request thread (2026-12-06: a `menu` call
    waited 3.5-15 s, so two calls could never make a double tap)."""
    now=time.monotonic()
    if now-_THREADS[0]>max_age:
        handle=kernel.CreateToolhelp32Snapshot(2,0)
        if handle in (None,C.c_void_p(-1).value):raise C.WinError(C.get_last_error())
        try:
            entry=ProcessEntry();entry.size=C.sizeof(entry);counts={}
            if kernel.Process32FirstW(handle,C.byref(entry)):
                while True:
                    counts[entry.pid]=entry.threads
                    if not kernel.Process32NextW(handle,C.byref(entry)):break
        finally:kernel.CloseHandle(handle)
        _THREADS[0],_THREADS[1]=now,counts
    return _THREADS[1]

def pid_dead(pid):
    """Gone, exited, or a shell without threads (a zombie). From the shared snapshot, not per-process system queries."""
    return not thread_counts().get(pid) or process_exited(pid)

def process_dead(p):
    return pid_dead(p.pid)

def processes():
    result=[]
    dead=[]
    try:dead=(read_journal() or {}).get('dead_processes',[])
    except JournalUnreadable:pass
    for pid,name in process_names():
        if name.lower() in NAMES:
            try:
                p=psutil.Process(pid)
                # A desktop VRChat of Orbiters' bridge in another profile is neither the owner's VR nor ours (vrchat_life).
                if name.lower()=='vrchat.exe' and vrchat_life.bridge_session(pid,p):continue
                info={'pid':pid,'name':name,'create_time':p.create_time()}
                if not pid_dead(pid) and not any(d['pid']==pid and d['create_time']==info['create_time'] for d in dead):result.append(info)
            except psutil.NoSuchProcess:pass
    return result

def same_process(info):
    try:
        p = psutil.Process(info['pid'])
        return p if p.create_time() == info['create_time'] and not process_dead(p) else None
    except psutil.NoSuchProcess:
        return None

def fsync_write(path, data):
    with open(path, 'wb') as f:
        f.write(data)
        f.flush()
        os.fsync(f.fileno())

def replace_retrying(tmp, path):
    for attempt in range(20):
        try:
            os.replace(tmp, path)
            return
        except PermissionError as error:
            # A concurrent journal reader can briefly deny DELETE sharing
            # on Windows. Keep the previous recovery intact while retrying.
            if getattr(error, 'winerror', None) not in (5, 32, 33) or attempt == 19:
                raise
            time.sleep(.05)

def atomic_json(path, value):
    """Temp file, flushed to disk (SBX-5: a power cut must not leave a renamed but empty file), then renamed over `path`.
    The journal also keeps session.prev.json, the same content written the same way, read when session.json is not."""
    path = Path(path)
    tmp = path.with_suffix('.tmp')
    try:
        fsync_write(tmp, json.dumps(value, indent=2).encode('utf-8'))
        replace_retrying(tmp, path)
    finally:
        tmp.unlink(missing_ok=True)
    if path == JOURNAL:
        prev = journal_prev().with_suffix('.tmp')
        try:
            fsync_write(prev, json.dumps(value, indent=2).encode('utf-8'))
            replace_retrying(prev, journal_prev())
        except OSError:
            pass   # the copy is a fallback only
        finally:
            prev.unlink(missing_ok=True)

def journal_prev():
    """session.prev.json: the same journal, written right after it, read when session.json is damaged."""
    return JOURNAL.with_name(JOURNAL.stem + '.prev.json')

class JournalUnreadable(RuntimeError):
    pass

def read_journal():
    """The recovery journal, or None when there is none. Falls back to session.prev.json when session.json is empty or
    corrupt; raises JournalUnreadable (with a message, never a bare JSON error) when neither can be read."""
    if not JOURNAL.exists() and not journal_prev().exists():
        return None
    errors = []
    for path in (JOURNAL, journal_prev()):
        try:
            j = json.loads(path.read_text(encoding='utf-8'))
            if isinstance(j, dict) and j.get('session'):
                return j
            errors.append(f'{path.name}: not a sandbox journal')
        except FileNotFoundError:
            errors.append(f'{path.name}: missing')
        except (OSError, ValueError) as error:
            errors.append(f'{path.name}: {error}')
    raise JournalUnreadable('The sandbox recovery journal cannot be read (' + '; '.join(errors) + '). Nothing was changed. '
                            'The backups are in ' + str(ROOT / 'backup') + ' (journal copy: backup/journal.json).')

def sha256_file(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()

def tree_sha256(path):
    return hashlib.sha256(json.dumps(sorted(tree_hashes(path).items())).encode()).hexdigest()

def fsync_tree(path):
    for p in Path(path).rglob('*'):
        if p.is_file():
            with open(p, 'rb+') as f:os.fsync(f.fileno())

def backup(journal, path, tree=False):
    """Copies `path` into this session's backup folder, flushed to disk and verified against the original by hash before
    it is journalled (SBX-5)."""
    entry = {'path': str(path), 'tree': tree, 'exists': path.exists()}
    saved = ROOT / 'backup' / str(len(journal['files']))
    if path.exists():
        if tree:
            shutil.copytree(path, saved)
            fsync_tree(saved)
            entry['tree_sha256'] = tree_sha256(path)
            if tree_sha256(saved) != entry['tree_sha256']:
                raise RuntimeError('Backup copy differs from its original (changed while copied?): ' + str(path))
        else:
            saved.parent.mkdir(parents=True, exist_ok=True)
            data = path.read_bytes()
            fsync_write(saved, data)
            entry['sha256'] = hashlib.sha256(data).hexdigest()
            if sha256_file(saved) != entry['sha256']:
                raise RuntimeError('Backup copy differs from its original: ' + str(path))
    entry['backup'] = str(saved)
    journal['files'].append(entry)

def backup_problem(entry):
    """Why this entry's backup must not be copied back ('' when it is sound): checked BEFORE any file is overwritten."""
    if client_kind(entry) or not entry['exists']:
        return ''
    saved = Path(entry['backup'])
    if not saved.exists():
        return 'backup missing: ' + str(saved)
    if entry['tree']:
        if not saved.is_dir():
            return 'backup is not a folder: ' + str(saved)
        if entry.get('tree_sha256') and tree_sha256(saved) != entry['tree_sha256']:
            return 'backup folder damaged (hash differs from the journal): ' + str(saved)
        return ''
    if sha256_file(saved) != entry.get('sha256'):
        return 'backup damaged (hash differs from the journal): ' + str(saved)
    return ''

def client_kind(entry):
    """'claude' / 'codex' for the two agent-client files (SBX-2), else None. Older journals list them as plain files."""
    if entry.get('client'):return entry['client']
    path=Path(entry['path'])
    if path.name=='.claude.json':return 'claude'
    if path.name=='config.toml' and path.parent.name=='.codex':return 'codex'
    return None

def client_backup(journal, path, kind):
    """Records only the bridge's own entry in an agent client's file, never the file (SBX-2: other sessions write it)."""
    saved = ROOT / 'backup' / str(len(journal['files']))
    saved.parent.mkdir(parents=True, exist_ok=True)
    snapshot = client_configs.snapshot(kind, path, HOME)
    data = json.dumps(snapshot).encode()
    saved.write_bytes(data)
    journal['files'].append({'path': str(path), 'tree': False, 'exists': snapshot['exists'], 'client': kind, 'backup': str(saved),
                             'sha256': hashlib.sha256(data).hexdigest()})

def restore_client(entry, j):
    """Puts back the bridge's entry in one agent-client file; every other byte's meaning stays as other programs left it."""
    kind=client_kind(entry)
    if not j.get('app_test_exe'):return 'no test program ran: left as it is'
    raw=Path(entry['backup']).read_bytes() if entry['exists'] or entry.get('client') else b''
    if entry.get('client'):saved=json.loads(raw)
    else:   # an older journal: the backup is the whole file; only the bridge's entry is taken from it
        text=raw.decode('utf-8-sig')
        saved={'exists':entry['exists'],'entry':(client_configs.claude_snapshot(text,HOME) if kind=='claude' else client_configs.codex_snapshot(text)) if entry['exists']
               else ({'user':None,'local':{}} if kind=='claude' else None)}
    return client_configs.restore(kind,entry['path'],saved,HOME)

def tree_hashes(path):
    return {str(p.relative_to(path)):hashlib.sha256(p.read_bytes()).hexdigest() for p in path.rglob('*') if p.is_file()}

def restore(expected_session=None):
    j = read_journal()
    if j is None:
        return {'restored': False, 'reason': 'no recovery journal'}
    if expected_session is not None and j['session']!=expected_session:
        return {'restored':False,'reason':'session changed'}
    if j.get('restored'):
        return {'restored': True, 'already_restored': True}
    if j.get('pid') != os.getpid() and j.get('owner_create_time') and same_process({'pid':j['pid'],'create_time':j['owner_create_time']}):
        try:remote({'action':'shutdown','force':True,'reason':'restore'},journal=j)
        except (OSError,urllib.error.URLError):pass # owner may already be closing its HTTP server
        # A clean VRChat close waits for its anti-cheat session and for EAC to unload (vrchat_life.close_vrchat).
        deadline=time.monotonic()+420
        while time.monotonic()<deadline:
            latest=read_journal()
            if latest['session']!=j['session']:return {'restored':False,'reason':'session changed'}
            if latest.get('restored'):return {'restored':True,'verified_files':len(latest['files'])}
            if not same_process({'pid':j['pid'],'create_time':j['owner_create_time']}):return restore_session(j['session'])
            time.sleep(.25)
        raise RuntimeError('Live sandbox did not finish restoration; inspect its error log')
    return restore_session(j['session'])

def restore_session(expected_session):
    # Owner shutdown is requested BEFORE taking this mutex: its finally block
    # must be able to restore while the caller waits for it. Watchdog and manual
    # retries serialize file mutation and re-read the journal under the mutex.
    mutex=kernel.CreateMutexW(None,False,'Local\\OrbitersVrSandboxRestore1112')
    if not mutex:raise C.WinError(C.get_last_error())
    acquired=False
    try:
        result=kernel.WaitForSingleObject(mutex,30000)
        if result not in (0,128):raise RuntimeError('Another restore did not finish within 30 seconds')
        acquired=True
        j=read_journal()
        if j is None:return {'restored':False,'reason':'no recovery journal'}
        if j['session']!=expected_session:return {'restored':False,'reason':'session changed'}
        if j.get('restored'):return {'restored':True,'already_restored':True}
        return restore_contents(j)
    finally:
        if acquired:kernel.ReleaseMutex(mutex)
        kernel.CloseHandle(mutex)

def blocking(foreign):
    """The foreign VR processes that forbid a file restore: any SteamVR process (it rewrites its settings from memory).
    A desktop VRChat alone (the owner playing without SteamVR) reads none of these files and does not block (SBX-1);
    with SteamVR running, it is listed too."""
    foreign=list(foreign)
    return foreign if any(p['name'].lower()!='vrchat.exe' for p in foreign) else []

VRCHAT_KEY = r'Software\VRChat\VRChat'

class FakeRegistryKey(dict):
    """Under the test base the registry is this in-memory key: no test reads or writes the owner's registry."""

TEST_REGISTRY = FakeRegistryKey() if BASE else None

def read_vrchat_window():
    """VRChat's saved window values (Unity's `Screenmanager ...` under HKCU/Software/VRChat/VRChat): [[name, type, value]],
    binary values as hex. The sandbox launches it windowed at 1280x720 and Unity saves that at quit (SBX-4)."""
    if TEST_REGISTRY is not None:
        return sorted([name,kind,value] for name,(kind,value) in TEST_REGISTRY.items() if name.startswith('Screenmanager'))
    import winreg
    values=[]
    try:key=winreg.OpenKey(winreg.HKEY_CURRENT_USER,VRCHAT_KEY)
    except FileNotFoundError:return values
    with key:
        i=0
        while True:
            try:name,value,kind=winreg.EnumValue(key,i)
            except OSError:break
            i+=1
            if name.startswith('Screenmanager'):
                values.append([name,kind,value.hex() if isinstance(value,bytes) else value])
    return sorted(values)

def write_vrchat_window(saved):
    """Puts the saved values back and deletes the `Screenmanager` values that did not exist then."""
    if TEST_REGISTRY is not None:
        for name in [n for n in TEST_REGISTRY if n.startswith('Screenmanager')]:del TEST_REGISTRY[name]
        TEST_REGISTRY.update({name:(kind,value) for name,kind,value in saved})
        return
    import winreg
    with winreg.CreateKey(winreg.HKEY_CURRENT_USER,VRCHAT_KEY) as key:
        keep={name for name,_,_ in saved}
        for name,_,_ in read_vrchat_window():
            if name not in keep:winreg.DeleteValue(key,name)
        for name,kind,value in saved:
            winreg.SetValueEx(key,name,0,kind,bytes.fromhex(value) if kind==winreg.REG_BINARY else value)

def restore_vrchat_window(j):
    """After the session's VRChat is gone: its saved window values back as they were before the session's first launch."""
    if 'vrchat_window' not in j:return 'no VRChat launched by the session'
    try:
        if read_vrchat_window()==j['vrchat_window']:return 'unchanged'
        write_vrchat_window(j['vrchat_window']);return 'put back'
    except OSError as error:return 'not put back: '+str(error)   # never blocks SteamVR's files

def restore_policy(entry):
    """'always' (the sandbox changes it), 'test_app' (only a test program of the session can have changed it: the installed
    app's own SteamVR driver folder) or 'keep' (journalled, never put back: Steam's app manifest, which the Steam client
    rewrites, SBX-9). Older journals have no policy: it follows from the path."""
    if entry.get('policy'):return entry['policy']
    path=Path(entry['path'])
    if path.name=='steamapps.vrmanifest':return 'keep'
    if entry['tree'] and path.name=='SteamVR' and path.parent.name=='Orbiters':return 'test_app'
    return 'always'

def kept_reason(entry,j):
    policy=restore_policy(entry)
    if policy=='keep':return 'never put back (written by the Steam client, not the sandbox)'
    if policy=='test_app' and not j.get('app_test_exe'):
        return "no test program ran in this session: the installed app's own version is kept"
    return ''

def restore_tree(entry,path,saved):
    """Puts a folder back as it was, only when it changed, and never half: the backup is copied beside it and verified,
    then the current folder is renamed away and the copy renamed in (SBX-9). 'unchanged' when nothing differed."""
    if entry['exists'] and path.is_dir() and (entry.get('tree_sha256') or tree_sha256(saved))==tree_sha256(path):return 'unchanged'
    if not entry['exists'] and not path.exists():return 'unchanged'
    new,old=path.with_name(path.name+'.sandbox-restore'),path.with_name(path.name+'.sandbox-old')
    for leftover in (new,old):
        if leftover.exists():shutil.rmtree(leftover)
    if entry['exists']:
        shutil.copytree(saved,new)
        if tree_sha256(new)!=(entry.get('tree_sha256') or tree_sha256(saved)):
            shutil.rmtree(new,ignore_errors=True);raise RuntimeError('Restore tree hash mismatch: '+str(path))
    try:
        if path.exists():os.replace(path,old)
    except OSError:
        shutil.rmtree(new,ignore_errors=True);raise
    if entry['exists']:os.replace(new,path)
    shutil.rmtree(old,ignore_errors=True)
    return 'restored'

def restore_contents(j):
    # Only stop exact process identities recorded by this session. Refuse a foreign VR session.
    owned = {(p['pid'], p['create_time']) for p in j['processes']}
    foreign = blocking(p for p in processes() if (p['pid'], p['create_time']) not in owned)
    if foreign:
        raise RuntimeError('Restore refused while unowned VR processes run: ' + json.dumps(foreign))
    if j.get('turn_app'):stop_app(j['turn_app'])
    elif j.get('app_test_exe') and not j.get('shared'):
        subprocess.run([j['app_test_exe'],'--quit'],timeout=20,creationflags=subprocess.CREATE_NO_WINDOW,check=True)
    # VRChat first and cleanly: a game killed during its anti-cheat start-up is what preceded the only
    # "EAC unload timeout" seen; SteamVR going away first also makes VRChat quit on its own.
    log=vrchat_life.Log(EAC_LOG)
    for info in j['processes']:
        if info['name'].lower()=='vrchat.exe' and same_process(info):
            vrchat_life.close_vrchat(log,info,'session restore')
    terminating=[]
    for info in sorted(j['processes'], key=lambda p: p['name'].lower() != 'vrmonitor.exe'):
        p = same_process(info)
        if p:
            try:
                p.terminate()
                terminating.append(p)
            except psutil.NoSuchProcess:
                pass
    _,remaining=psutil.wait_procs(terminating,timeout=10)
    still_running={(p['pid'],p['create_time']) for p in processes()}
    remaining=[p for p in remaining if (p.pid,p.create_time()) in still_running]
    warnings=[p.pid for p in remaining if process_dead(p) or terminate_dead_helper(p)]
    remaining=[p for p in remaining if p.pid not in warnings]
    if remaining:
        raise RuntimeError('Owned processes did not exit after terminate: '+json.dumps([p.pid for p in remaining]))
    if blocking(p for p in processes() if p['pid'] not in warnings and (p['pid'],p['create_time']) not in owned):
        raise RuntimeError('VR processes remain; configuration retained for standalone restore')
    if [p for p in processes() if (p['pid'],p['create_time']) in owned and p['pid'] not in warnings]:
        raise RuntimeError('VR processes remain; configuration retained for standalone restore')
    # Every backup is checked before anything is overwritten (SBX-5): a damaged one is never copied over a real file. The
    # sound ones are still put back; the journal stays unrestored and says which one needs a person.
    damaged={entry['path']:problem for entry in j['files'] if not kept_reason(entry,j) and (problem:=backup_problem(entry))}
    clients={};kept={}
    window=restore_vrchat_window(j)
    for entry in j['files']:
        path, saved = Path(entry['path']), Path(entry['backup'])
        if entry['path'] in damaged:
            continue
        if client_kind(entry):
            clients[entry['path']]=restore_client(entry,j)
        elif (why:=kept_reason(entry,j)):
            kept[entry['path']]=why
        elif entry['tree']:
            if restore_tree(entry,path,saved)=='unchanged':kept[entry['path']]='unchanged since the backup'
        elif entry['exists']:
            # Beside the target, flushed and verified, then renamed over it: the real file is never half written.
            tmp=path.with_name(path.name+'.sandbox-restore')
            try:
                fsync_write(tmp,saved.read_bytes())
                if sha256_file(tmp)!=entry['sha256']:raise RuntimeError('Restore hash mismatch: ' + str(path))
                replace_retrying(tmp,path)
            finally:tmp.unlink(missing_ok=True)
        else:
            path.unlink(missing_ok=True)
    if damaged:
        raise RuntimeError('Not restored, damaged backup (the other files were put back): '+json.dumps(damaged))
    j['restored'] = True
    j['dead_processes']=[info for info in j['processes'] if info['pid'] in warnings]
    atomic_json(JOURNAL, j)
    note_restored(j['session'],'restore')
    copy=Path(j['files'][0]['backup']).parent/'journal.json' if j['files'] else None
    if copy and copy.exists():
        try:atomic_json(copy,{k:v for k,v in j.items() if k!='token'})   # the folder says it was restored (prune_backups)
        except OSError:pass
    if j.get('app_restore_exe'):
        created=j.get('created',time.time())
        def quitting():
            n=0
            for p in installed_app_processes()[1]:
                try:n+=p.is_running() and p.create_time()<created
                except psutil.Error:pass
            return n
        j['app_restart']=restart_app(j,quitting,installed_service_running,start_as_the_person)
        atomic_json(JOURNAL, j)
        if copy and copy.exists():
            try:atomic_json(copy,{k:v for k,v in j.items() if k!='token'})
            except OSError:pass
        if not j['app_restart']['running']:
            # Never silent: the person's Orbiters is off after a session (SBX-1's rule for files, here for the app).
            now=time.strftime('%Y-%m-%d %H:%M:%S')
            with ORPHAN_LOG.open('a',encoding='utf-8') as log:
                log.write(f"{now} restore: session {j['session']} restored its files but the person's Orbiters is NOT running "
                          f"after two starts ({json.dumps(j['app_restart'])}): start {j['app_restore_exe']} {' '.join(j.get('app_restore_args') or [])}\n")
    # Do not release somebody else's lock.
    if LOCK.exists() and json.loads(LOCK.read_text())['session'] == j['session']:
        LOCK.unlink()
    return {'restored': True, 'verified_files': len(j['files']), 'leftover_dead_pids': warnings, 'client_files': clients, 'kept': kept, 'vrchat_window': window}

def service_args(cmdlines):
    """The installed service's own arguments among its processes' command lines (its `--window`/`--overlay`/`--orbit-desktop`
    children left out), or None. A plain start opens its window and `--hidden` does not, and an update's relaunch keeps
    whichever it was (relaunch.rs): the restore starts it exactly so (2026-12-10: it came back `--hidden`, started plainly before)."""
    for cmd in cmdlines:
        args=list(cmd[1:])
        if not any(a in args for a in ('--window','--overlay','--orbit-desktop')):return args
    return None

def unblock_sandbox(config):
    """The session's own steamvr.vrsettings (journalled, the owner's bytes come back at the end): the sandbox driver on and never
    blocked, and SteamVR's Safe Mode off (`steamvr.enableSafeMode`), so a crash's record cannot block it at the next start."""
    config.setdefault('steamvr', {})['enableSafeMode'] = False
    config['driver_orbiters_sandbox'] = {'enable': True}
    return config

def new_text(log, mark):
    """What `log` gained past byte `mark`; all of it if it is shorter (SteamVR rotated it to a .previous file)."""
    with open(log,'rb') as f:
        size=f.seek(0,2)
        f.seek(mark if size>=mark else 0)
        return f.read().decode('utf-8',errors='replace')

def driver_verdict(text):
    """The sandbox driver's fate in one SteamVR start's vrserver.txt: 'blocked' (Safe Mode), 'loaded', or None (not yet said)."""
    if "Can't load forced driver orbiters_sandbox" in text or 'Not loading driver orbiters_sandbox because it was blocked' in text:
        return 'blocked'
    if 'Loaded server driver orbiters_sandbox' in text:
        return 'loaded'
    return None

INHERIT_APP_S = 1800   # a journal this recent that stopped the person's app, which is not back: its record is carried over

def app_record(found, cmdlines, visible, install, before, now):
    """What a session start records to restart the person's app at its end. `found`: installed processes running now.
    None running and a journal of the last `INHERIT_APP_S` that stopped it with no proof it came back (`app_restart`):
    that journal's record (2026-12-12: a start gave up while the app was still quitting, its restore's restart was lost
    in the quitting instance, and each retried start, finding nothing, recorded nothing: the app stayed off 24 minutes)."""
    if found:
        return {'app_restore_exe':str(install),'app_was_visible':visible,'app_restore_args':service_args(cmdlines)}
    b=before or {}
    if b.get('app_restore_exe') and not (b.get('app_restart') or {}).get('running') and now-b.get('created',0)<INHERIT_APP_S:
        return {'app_restore_exe':b['app_restore_exe'],'app_was_visible':b.get('app_was_visible'),
                'app_restore_args':b.get('app_restore_args'),'app_inherited_from':b.get('session')}
    return {'app_restore_exe':None,'app_was_visible':False,'app_restore_args':None}

def restart_app(j, quitting, service_running, launch, wait_s=30, quit_wait_s=90, sleep=time.sleep, clock=time.monotonic):
    """Starts the person's app again and PROVES it runs: {'running': bool, ...}, kept in the journal as `app_restart`.
    - First waits up to `quit_wait_s` for the instance the session stopped to finish quitting (`quitting()` -> how many
      are left): a start while it quits hands over to it and vanishes (single instance).
    - Already running (somebody started it): nothing is launched.
    - Else `restart_commands`, then up to `wait_s` for its service; one more try, then 'running': False."""
    end=clock()+quit_wait_s
    while quitting() and clock()<end:sleep(1)
    left=quitting()
    if service_running():
        return {'running':True,'launched':0,'old_left':left}
    for attempt in (1,2):
        for args in restart_commands(j):
            launch(args);sleep(2)   # `--show` asks the service just started
        end=clock()+wait_s
        while clock()<end:
            if service_running():return {'running':True,'launched':attempt,'old_left':left}
            sleep(1)
    return {'running':False,'launched':2,'old_left':left}

def shortcut_script(args,link):
    """PowerShell that writes the shortcut `link` to the command `args`."""
    quote=lambda s:"'"+str(s).replace("'","''")+"'"
    return (f"$s=(New-Object -ComObject WScript.Shell).CreateShortcut({quote(link)});$s.TargetPath={quote(args[0])};"
            f"$s.Arguments={quote(subprocess.list2cmdline(args[1:]))};$s.WorkingDirectory={quote(Path(args[0]).parent)};$s.Save()")

def start_as_the_person(args,run=subprocess.run):
    """Starts the person's app through Explorer, as their own click does. Started from here it belonged to the shell of the agent
    whose turn ended, and died with it (2026-12-22). Explorer takes no arguments for a program: a shortcut carries them. Its
    environment is Explorer's, so nothing of the sandbox reaches the app; `installed_app_env` stays for the script itself."""
    link=ROOT/'restart'/f'app-{os.getpid()}-{time.time_ns()}.lnk';link.parent.mkdir(parents=True,exist_ok=True)
    for old in link.parent.glob('app-*.lnk'):old.unlink(missing_ok=True)
    run(['powershell','-NoProfile','-NonInteractive','-Command',shortcut_script(args,link)],timeout=60,check=True,
        env=installed_app_env(),creationflags=subprocess.CREATE_NO_WINDOW)
    # Explorer answers 1 even when it started the program: `restart_app` proves the service runs.
    run(['explorer.exe',str(link)],timeout=30,env=installed_app_env())

def installed_app_env(base=None):
    """Environment for restarting the person's installed Orbiters: strips sandbox-only flags so a caller shell that set
    `ORBITERS_NO_NETWORK_LISTENING=1` (2026-12-16: silenced VRChat OSCQuery discovery across subsequent updates) never
    leaks them into the installed app."""
    src=os.environ if base is None else base
    exact={'ORBITERS_NO_NETWORK_LISTENING','ORBITERS_VRCHAT_OSCQUERY_FILE'}
    prefixes=('ORBITERS_VR_SANDBOX_','ORBITERS_SANDBOX_')
    return {k:v for k,v in src.items() if k.upper() not in exact and not k.upper().startswith(prefixes)}

def installed_app_processes():
    install=LOCAL/'Programs/Orbiters - N4N0/orbiters-desktop.exe'
    found=[]
    for p in psutil.process_iter(['name']):
        try:
            if p.info['name']==install.name and Path(p.exe()).resolve()==install.resolve():found.append(p)
        except psutil.Error:pass
    return install,found

def installed_service_running():
    for p in installed_app_processes()[1]:
        try:
            if p.is_running() and not any(a in p.cmdline() for a in ('--window','--overlay','--orbit-desktop')):return True
        except psutil.Error:pass
    return False

def restart_commands(j):
    """What restore runs to start the person's app again: the service with its recorded arguments, then `--show` where its
    window was open and those arguments hide it. A journal from before `app_restore_args`: the earlier rule."""
    exe=j['app_restore_exe'];recorded=j.get('app_restore_args')
    if not isinstance(recorded,list):return [[exe]+([] if j.get('app_was_visible') else ['--hidden'])]
    commands=[[exe]+recorded]
    if j.get('app_was_visible') and '--hidden' in recorded:commands.append([exe,'--show'])
    return commands

def note_unrestored(session, why, by):
    """A dead session could not be restored: a dated line in orphan.log and RESTORE-NEEDED.txt saying why and what heals
    it. The refusal itself stays (restoring while the owner's SteamVR runs does not work: it rewrites its settings from
    memory); this makes it impossible to miss (SBX-1)."""
    now=time.strftime('%Y-%m-%d %H:%M:%S')
    ROOT.mkdir(parents=True,exist_ok=True)
    with ORPHAN_LOG.open('a',encoding='utf-8') as log:log.write(f'{now} {by}: session {session} NOT restored: {why}\n')
    first=now
    try:
        old=MARKER.read_text(encoding='utf-8')
        if f'session {session},' in old:first=re.search(r'since (\S+ \S+)\)',old).group(1)
    except (OSError,AttributeError):pass
    text=(f'SteamVR may still be set to the Orbiters test headset (sandbox session {session}, not restored since {first}).\n'
          f'Last attempt {now} by {by}: {why}\n\n'
          'SteamVR then says "Headset Not Detected". To heal: close SteamVR (and a VRChat started in VR); the watcher or the\n'
          'scheduled task "Orbiters VR sandbox restore" puts the files back within minutes (at the latest at the next logon), or run\n'
          '  python bridge/vr-sandbox/sandbox.py restore-orphan\n'
          'Every attempt: '+str(ORPHAN_LOG)+'\n')
    write_file_atomic(MARKER,text.encode('utf-8'))

def note_restored(session, by):
    if MARKER.exists():
        ROOT.mkdir(parents=True,exist_ok=True)
        with ORPHAN_LOG.open('a',encoding='utf-8') as log:log.write(time.strftime('%Y-%m-%d %H:%M:%S')+f' {by}: session {session} restored\n')
        MARKER.unlink(missing_ok=True)

def write_file_atomic(path, data):
    client_configs.write_atomic(path, data)

def watch(identity, session, sleep=time.sleep, clock=time.monotonic):
    """Started with every session, outside its process tree: once the controller is gone, restores, and keeps retrying
    with back-off (5 s up to 2 min) until restored, until another session's journal replaces this one, or until there is
    no journal (SBX-1: it used to try once and give up)."""
    while same_process(identity):sleep(.5)
    delay=5;last=(None,0.0)
    while True:
        try:
            result=restore(expected_session=session)
            if result.get('restored'):
                note_restored(session,'watcher');return result
            if result.get('reason') in ('session changed','no recovery journal'):return result
            why=result.get('reason','not restored')
        except Exception as error:why=f'{type(error).__name__}: {error}'
        # A line when the reason changes, else every 30 minutes: a long refusal must not grow the log by 720 lines a day.
        if why!=last[0] or clock()-last[1]>=1800:
            note_unrestored(session,why,'watcher');last=(why,clock())
        sleep(delay);delay=min(delay*2,120)

def announce_app(pid,vrchat=None,handed=None):
    """Starts the sandbox's mDNS answers for a test app (oscannounce, 2026-12-12), and hands it the session's VRChat OSCQuery
    service in `handed` (`vrchat` gives that VRChat's pid), logged in osc-announce.log. A test base announces nothing: tests
    never bind the network."""
    if BASE:return None
    import oscannounce
    def said(line,path=ROOT/'osc-announce.log'):
        with path.open('a',encoding='utf-8') as f:f.write(time.strftime('%Y-%m-%dT%H:%M:%S ')+line+'\n')
    return oscannounce.Announcer(pid,sys.executable,say=said,vrchat=vrchat,handed=handed).start()

def stop_app(app,timeout=20):
    """Stops one test program of a turn: its own --quit, then a kill if it stays. Never another program."""
    if not app:return None
    p=same_process({'pid':app['pid'],'create_time':app['create_time']})
    if not p:return 'already gone'
    try:subprocess.run([app['exe'],'--quit'],timeout=timeout,creationflags=subprocess.CREATE_NO_WINDOW)
    except (OSError,subprocess.TimeoutExpired):pass
    try:
        p.wait(timeout);return 'quit'
    except psutil.TimeoutExpired:
        p.kill();p.wait(10);return 'killed after --quit timed out'
    except psutil.NoSuchProcess:return 'quit'

def private_address(ip):
    parts=ip.split('.')
    if len(parts)!=4:return ip.lower().startswith(('fe80','fd'))
    try:a,b=int(parts[0]),int(parts[1])
    except ValueError:return False
    return a==10 or (a==192 and b==168) or (a==172 and 16<=b<=31)

def headset_connected():
    """The owner's headset is on: Virtual Desktop's streamer holds a TCP connection to a device on the local network
    (its idle connection goes to VD's internet service, which is ignored). Not yet seen with a real headset
    connection (none was made while this was written, 2026-11-13); it errs towards yielding.
    2026-12-07 13:36Z false yield: after an Ethernet link drop (13:36:14-22Z) the streamer's own HTTP client held a
    connection to the router (192.168.1.254:80) past HEADSET_HOLD_S and the session closed VRChat (11-14 20:41 too). Only
    connections whose REMOTE port is a web/UPnP service are dropped: a headset's end is its OS's ephemeral port or VD's own
    3881x, never one of these. Everything else still counts (a missed real headset is worse than a false yield)."""
    for info in vrchat_life.game_processes({'virtualdesktop.streamer.exe'}):
        try:
            for c in psutil.Process(info['pid']).connections('tcp'):
                if c.raddr and c.raddr.port in NOT_A_HEADSET_PORTS:continue
                if c.status=='ESTABLISHED' and c.raddr and private_address(c.raddr.ip):return True
        except psutil.Error:pass
    return False

def owner_wants_vr():
    if YIELD.exists():return 'yield requested ('+str(YIELD)+')'
    if headset_connected():return "the owner's headset connected through Virtual Desktop"
    return None

def current_render():
    try:
        w,h=(int(x) for x in RENDER.read_text().split()[:2])
        if 256<=w<=4096 and 256<=h<=4096:return [w,h]
    except (OSError,ValueError):pass
    return list(DEFAULT_RENDER)

def menu_panels(image):
    """VRChat menu panels seen in a left-eye picture: [(x, y, w, h)] in a 1584x1728 frame. A panel is VRChat's
    neutral dark grey (not the world's navy), a mostly filled box at least 250 px wide, clear of the top and not spanning
    the frame from side to side (a dark sky, wall or floor does); one cut by the bottom edge (the Quick Menu by the left hand with the head level)
    counts with less of its height. Checked 2026-12-06 on batch-1207 sandbox-preflight/regress (16 labelled pictures,
    Quick Menu, main menu and none, head 35 deg down) and this session's neutral/ captures (head level)."""
    import warnings
    with warnings.catch_warnings():
        warnings.simplefilter('ignore')
        import cv2
        import numpy as np
    f=cv2.resize(image,(1584,1728),interpolation=cv2.INTER_AREA).astype(int)
    mx,mn=f.max(2),f.min(2)
    mask=((mx-mn)<16)&(mx<55)&(mx>8)
    m=cv2.morphologyEx(mask.astype(np.uint8),cv2.MORPH_CLOSE,np.ones((15,15),np.uint8))
    n,_,stats,_=cv2.connectedComponentsWithStats(m)
    found=[]
    for x,y,w,h,a in stats[1:]:
        if w<250 or a/(w*h)<.42 or h>1.3*w:continue
        if y<=3 or (x<=3 and x+w>=1581):continue
        if h<(.25 if y+h>=1725 else .4)*w:continue
        found.append((int(x),int(y),int(w),int(h)))
    return found

def menu_panel_share(path):
    """1.0 when a VRChat menu panel is seen in the left-eye capture, else 0.0 (menu_panels). Until 2026-12-06 this
    counted navy pixels low in the view: on the navy indoor floor of After The Rain it read 1.00 with NO menu and 0.49
    with the Quick Menu, so close_menus' "was open, closed" opened the Quick Menu (the day's 'Quick Menu left open'
    traps)."""
    import warnings
    with warnings.catch_warnings():
        warnings.simplefilter('ignore')
        import cv2
    image=cv2.imread(path)
    if image is None:raise RuntimeError('unreadable capture '+path)
    return 1.0 if menu_panels(image) else 0.0

def disable_autolaunch(folder):
    changed=[]
    for path in sorted(Path(folder).glob('*.vrappconfig')):
        try:config=json.loads(path.read_text(encoding='utf-8-sig'))
        except (OSError,ValueError):continue
        if config.get('autolaunch'):
            config['autolaunch']=False
            atomic_json(path,config)
            changed.append(path.stem)
    return changed

def sandbox_leftovers(settings=None, paths=None):
    """What in SteamVR's live files only a sandbox session puts there ([] when they are clean)."""
    found=[]
    try:
        config=json.loads(Path(settings or SETTINGS).read_text(encoding='utf-8-sig'))
        if (config.get('steamvr') or {}).get('forcedDriver')=='orbiters_sandbox':found.append('steamvr.forcedDriver is orbiters_sandbox')
        if 'driver_orbiters_sandbox' in config:found.append('steamvr.vrsettings has driver_orbiters_sandbox')
    except FileNotFoundError:pass
    except (OSError,ValueError) as error:found.append(f'steamvr.vrsettings unreadable ({error})')
    try:
        drivers=json.loads(Path(paths or PATHS).read_text(encoding='utf-8-sig')).get('external_drivers') or []
        ours=os.path.normcase(str(ROOT/'driver'))
        if any(os.path.normcase(str(d))==ours or 'vr-sandbox' in str(d).lower() for d in drivers):
            found.append('openvrpaths.vrpath lists the sandbox driver')
    except FileNotFoundError:pass
    except (OSError,ValueError) as error:found.append(f'openvrpaths.vrpath unreadable ({error})')
    return found

def prune_backups(keep=5):
    """SBX-16a: earlier backup-<ns> folders pile up (110 seen, each with a copy of the bridge's token). Keeps the `keep`
    newest, the newest whose SteamVR files are clean (SBX-15's way back) and any whose own journal.json is unrestored;
    deletes the others. Returns the names deleted."""
    folders=sorted(ROOT.glob('backup-*'),key=lambda p:p.name,reverse=True)
    keep_names={p.name for p in folders[:keep]}
    for folder in folders:
        if not sandbox_leftovers(folder/'1',folder/'0') and (folder/'0').is_file():keep_names.add(folder.name);break
    deleted=[]
    for folder in folders:
        if folder.name in keep_names:continue
        try:
            if not json.loads((folder/'journal.json').read_text()).get('restored'):continue
        except FileNotFoundError:pass        # older folders describe nothing: only their age counts
        except (OSError,ValueError):continue
        shutil.rmtree(folder,ignore_errors=True);deleted.append(folder.name)
    return deleted

def clean_backup_hint():
    """The newest earlier backup folder whose SteamVR files are clean, for a person to restore from."""
    for folder in sorted(ROOT.glob('backup*'),key=lambda p:p.stat().st_mtime,reverse=True):
        settings,paths=folder/'1',folder/'0'
        if settings.is_file() and paths.is_file() and not sandbox_leftovers(settings,paths):
            return (f'The newest clean originals are in {folder} (0 = {PATHS}, 1 = {SETTINGS}); put them back by hand once '
                    'SteamVR is closed, or run `sandbox.py restore-orphan` if the journal is only unreadable.')
    return 'No clean earlier backup was found in '+str(ROOT)+'.'

def owner_file(owner):
    return LEASES/(re.sub(r'[^A-Za-z0-9._-]','_',owner)+'.json')

class Session:
    def __init__(self):
        self.stop = threading.Event()
        self.guard = threading.Lock()
        self.j = None
        self.lease = lease.new_state(time.time())
        self.eac = vrchat_life.Log(EAC_LOG)
        self.render = current_render()
        self.shutdown_reason = None
        self.headset_since = None
        self.vrchat_seen = None

    def devices(self):
        self.mm = mmap.mmap(-1, C.sizeof(Shared), tagname='Local\\OrbitersVrSandbox1112')
        self.shared = Shared.from_buffer(self.mm)
        self.mutex = kernel.CreateMutexW(None, False, 'Local\\OrbitersVrSandbox1112Mutex')
        self.shared.magic, self.shared.version, self.shared.owner = 0x56523132, 1, os.getpid()
        for i, d in enumerate(self.shared.devices):
            d.p[:] = NEUTRAL_POSES[i]
            d.q[:] = [1, 0, 0, 0]

    def start(self, stream='shared', keep_app=False):
        ROOT.mkdir(parents=True, exist_ok=True)
        running = processes()
        if running:
            raise RuntimeError('Person is using VR; no changes made: ' + json.dumps(running))
        previous=read_journal()   # an unreadable journal refuses here too (JournalUnreadable), before any change
        if previous and not previous.get('restored'):
            raise RuntimeError('Unrestored session exists; run restore first')
        self.before=previous   # its app record is carried over if that app never came back (app_record)
        wants=owner_wants_vr()
        if wants:raise RuntimeError('Not starting: '+wants)
        left=sandbox_leftovers()
        if left:
            # SBX-15: backing these up would make the sandbox state the "original" that this session's restore puts back.
            raise RuntimeError('SteamVR still holds a sandbox state from a session that was not restored ('+'; '.join(left)+'); '
                               'nothing was changed. '+clean_backup_hint())
        identity = secrets.token_hex(16)
        # Same keys as before the shared session (older scripts read session/pid/stream/time); `shared` is new.
        lock = {'session': identity, 'pid': os.getpid(), 'owner_create_time': psutil.Process().create_time(), 'stream': stream,
                'time': time.time(), 'shared': True}
        with LOCK.open('x') as f:
            json.dump(lock, f)
        self.j = {'session': identity, 'pid': os.getpid(), 'owner_create_time':psutil.Process().create_time(), 'created': time.time(), 'token': secrets.token_hex(32), 'files': [], 'processes': [], 'restored': False, 'shared': True, 'render': self.render}
        # Keep old recoveries; every new session gets its own backup directory.
        old = ROOT / 'backup'
        if old.exists():
            old.rename(ROOT / ('backup-' + str(time.time_ns())))
        self.j['pruned_backups']=len(prune_backups())
        for path in [PATHS, SETTINGS, STEAM/'config/chaperone_info.vrchap', STEAM/'config/steamvr.vrappconfig', STEAM/'config/steamapps.vrmanifest']:
            backup(self.j, path)
        for path in [STEAM/'config/vrappconfig', LOCAL/'Orbiters/SteamVR']:
            backup(self.j, path, tree=True)
        for entry in self.j['files']:entry['policy']=restore_policy(entry)
        atomic_json(JOURNAL, self.j)
        # Each backup folder describes itself: what it holds survives a lost journal (SBX-15).
        atomic_json(ROOT/'backup'/'journal.json', {k:v for k,v in self.j.items() if k!='token'})
        self.j['restorer']=refresh_restorer()
        # Recovery outlives the control server, including an abrupt crash.
        detached([sys.executable, __file__, 'watch', str(os.getpid()), str(psutil.Process().create_time()), self.j['session']])
        self.devices()
        config = json.loads(SETTINGS.read_text(encoding='utf-8-sig')) if SETTINGS.exists() else {}
        config.setdefault('steamvr', {}).update({'forcedDriver': 'orbiters_sandbox', 'forcedHmd': 'orbiters-sandbox-head', 'activateMultipleDrivers': True, 'enableHomeApp': False, 'supersampleScale': 1.0, 'showMirrorView': False})
        # A startup dashboard intercepts the emulated camera wheel and covers
        # the eye pictures. Disable it only in this journalled test session;
        # restore_contents restores the original settings bytes afterward.
        config.setdefault('dashboard', {})['enableDashboard'] = False
        unblock_sandbox(config)
        for directory in (RUNTIME/'drivers').iterdir():
            if directory.is_dir():
                config.setdefault('driver_'+directory.name,{})['enable']=False
        # Prevent unrelated drivers and utility overlays from changing emulated poses.
        config.setdefault('steamvr', {})['activateMultipleDrivers'] = False
        atomic_json(SETTINGS, config)
        paths = json.loads(PATHS.read_text(encoding='utf-8-sig'))
        paths['external_drivers'] = [str(ROOT/'driver')]
        atomic_json(PATHS, paths)
        # SteamVR starts every overlay app marked autolaunch (Enzo's Orbiters, OVR Toolkit, XSOverlay, SlimeVR, Standable,
        # SpaceCalibrator... seen in the sandbox's vrserver log on 2026-11-13, two of them crashing each time). Off in
        # this session only: the vrappconfig folder is journalled and restored byte for byte.
        report=disable_autolaunch(STEAM/'config/vrappconfig')
        self.j['autolaunch_disabled']=report;atomic_json(JOURNAL,self.j)
        # Enzo's installed Orbiters must not attach to the emulated SteamVR (its overlays would be in every turn's
        # pictures and it would write his real logs about sandbox runs): stopped before SteamVR starts, back at the end.
        # keep_app (a VRChat bridge session in VR, nofocus 2026-11-15): the person's installed Orbiters runs the bridge
        # that drives this session's VRChat, so it stays; that build leaves a sandbox's SteamVR alone (no overlay, no sound
        # devices: `orbiters_core::steamvr_sandbox`).
        self.j['keep_app']=bool(keep_app);atomic_json(JOURNAL,self.j)
        if not keep_app:self.stop_installed_app()
        self.eac.write('session_start', session=identity, render=self.render, keep_app=bool(keep_app))
        proc = self.start_steamvr()
        self.record()
        self.publish()
        return proc

    def start_steamvr(self, log=None, wait_s=60):
        """SteamVR started, proven to have loaded the sandbox driver from this start's vrserver.txt. Safe Mode (a crash's record:
        2026-12-12 its watchdog aborted vrserver, the next start blocked `orbiters_sandbox` and every capture failed "HMD Not Known")
        gets our own SteamVR stopped, the session's settings unblocked, and one more start; twice blocked: a plain error."""
        log=log or STEAM/'logs/vrserver.txt'
        for attempt in (1,2):
            # vrserver.txt is appended to across starts (one file from 03:08 to 03:24 on 2026-12-12): only what this start writes
            # after `mark` counts. Reading the whole file judged eight good starts by an old "Can't load" line and killed them.
            try:mark=log.stat().st_size
            except OSError:mark=0
            proc=subprocess.Popen([str(RUNTIME/'bin/win64/vrstartup.exe')], creationflags=subprocess.CREATE_NO_WINDOW)
            verdict=None;end=time.monotonic()+wait_s
            while verdict is None and time.monotonic()<end:
                time.sleep(1)
                try:verdict=driver_verdict(new_text(log,mark))
                except OSError:pass
            self.eac.write('steamvr_driver',attempt=attempt,verdict=verdict)
            if verdict!='blocked':return proc
            # Every VR process is ours here: start() refused to begin while any ran.
            ours=[p for p in psutil.process_iter(['name']) if (p.info['name'] or '').lower() in NAMES-{'vrchat.exe'}]
            for p in ours:
                try:p.terminate()
                except psutil.Error:pass
            _,alive=psutil.wait_procs(ours,timeout=15)
            for p in alive:
                try:p.kill()
                except psutil.Error:pass
            atomic_json(SETTINGS,unblock_sandbox(json.loads(SETTINGS.read_text(encoding='utf-8-sig'))))
        raise RuntimeError("SteamVR's Safe Mode blocked the sandbox driver twice (vrserver.txt: \"Can't load forced driver "
                           "orbiters_sandbox\"); its settings were unblocked between the two starts. Nothing of the owner's changed.")

    def stop_installed_app(self):
        install,previous=installed_app_processes()
        appdir=ROAMING/'Orbiters/Desktop'
        visible=any('--window' in p.cmdline() for p in previous if p.is_running())
        cmdlines=[]
        for p in previous:
            try:cmdlines.append(p.cmdline())
            except psutil.Error:pass
        # Restarted at the end if it was running now, with the service's own arguments (service_args), or if a recent
        # journal stopped it and it never came back (app_record).
        self.j.update(app_record(previous,cmdlines,visible,install,getattr(self,'before',None),time.time()))
        atomic_json(JOURNAL,self.j)
        # --quit only signals the service. Wait for its existing processes to exit before anything else, or
        # single-instance arbitration can silently discard a test program while the installed one shuts down.
        if previous:subprocess.run([str(install),'--quit'],timeout=20,creationflags=subprocess.CREATE_NO_WINDOW,check=True)
        _,alive=psutil.wait_procs(previous,timeout=20)
        if alive:raise RuntimeError('Installed Orbiters did not finish quitting')
        # Test programs share these files with the installed app; the journal restores their bytes at the end. Taken
        # after the app's quit (SBX-3): it saves pending settings at shutdown, and that save is the owner's.
        for path in [appdir/'settings.json',appdir/'vrchat-bridge.dat']:
            backup(self.j,path)
        # Claude Code and Codex sessions keep writing these during a session: only the bridge's own entry is recorded.
        client_backup(self.j,HOME/'.codex/config.toml','codex');client_backup(self.j,HOME/'.claude.json','claude')
        # Only now: a test program may start (the `app` action stops the installed app again while this is unset).
        self.j['installed_app_stopped']=True
        atomic_json(JOURNAL,self.j)

    def record(self):
        known = {(p['pid'],p['create_time']) for p in self.j['processes']}
        for p in processes():
            if (p['pid'],p['create_time']) not in known:
                if p['name'].lower()=='vrchat.exe':
                    link=self.j.get('launch_link')
                    # One live VRChat per session; a new one after a crash or a cold relaunch is recorded again.
                    if not link or any(x['name'].lower()=='vrchat.exe' and same_process(x) for x in self.j['processes']):continue
                    try:
                        if link not in psutil.Process(p['pid']).cmdline():continue
                    except psutil.Error:continue
                self.j['processes'].append(p)
                known.add((p['pid'],p['create_time']))
        atomic_json(JOURNAL, self.j)

    def osc_in(self):
        """The OSC port the session's VRChat listens on: 9000, or its profile's own (bridge convention 9000+10N)."""
        return (self.j or {}).get('osc_in',9000)

    def vrchat(self):
        """The session's live VRChat (journal identity), or None."""
        for info in reversed(self.j['processes']):
            if info['name'].lower()=='vrchat.exe' and same_process(info):return info
        return None

    # ---- shared session: turns ------------------------------------------------------------------------------
    def publish(self):
        now=time.time();v=self.vrchat() if self.j else None
        state={'session':self.j and self.j['session'],'controller_pid':os.getpid(),'updated':now,'render':self.render,
               'vrchat':v and {'pid':v['pid'],'age_s':round(now-v['create_time'])},'home':self.j and self.j.get('home_link'),
               'lease':lease.public(self.lease,now),'history':self.lease['history'][-20:]}
        try:atomic_json(STATE,state)
        except OSError:pass
        return state

    def grant_file(self,owner,token):
        LEASES.mkdir(parents=True,exist_ok=True)
        atomic_json(owner_file(owner),{'owner':owner,'token':token,'session':self.j['session'],'time':time.time()})

    def end_turn(self,reason,owner=None,token=None):
        holder=lease.end_turn(self.lease,time.time(),reason,owner,token)
        if not holder:return None
        report={'owner':holder['owner'],'reason':reason}
        if holder.get('app'):
            report['app']=stop_app(holder['app'])
            self.j.pop('turn_app',None);atomic_json(JOURNAL,self.j)
        report['neutral']=self.neutral()
        report['avatar_moved_since_launch']=self.j.get('moved',False)
        owner_file(holder['owner']).unlink(missing_ok=True)
        self.eac.write('turn_end',**report)
        # The idle countdown starts once the turn's clean-up is over, not when it began.
        if self.lease['holder'] is None:self.lease['idle_since']=time.time()
        self.publish()
        return report

    def neutral(self):
        """The known starting point of every turn: no input held, head and hands at their start poses, VRChat's camera
        off and not flying (OSC), and every VRChat menu closed, checked in VRChat's own log ("Immobile status changed
        to: True/False" follows its menus; a short left Y press toggles them). The avatar's place in the world is
        reported, not reset: a link sent to a running VRChat only opens its world page and waits for a click
        (2026-11-13 15:51, "Attempted to change instance ID for an existing instance"), and rejoining needs a relaunch,
        which is what this shared session avoids. `acquire --cold` gives a fresh spawn."""
        done={}
        with self.guard:
            if kernel.WaitForSingleObject(self.mutex,1000)!=0:raise RuntimeError('IPC mutex timeout')
            try:
                for i,d in enumerate(self.shared.devices):
                    d.inputs[:]=[0]*20;d.p[:]=NEUTRAL_POSES[i];d.q[:]=[1,0,0,0]
            finally:kernel.ReleaseMutex(self.mutex)
        done['inputs_released']=True;done['poses']='start poses'
        v=self.vrchat()
        if not v:return {**done,'vrchat':'not running'}
        for address,payload in ((b'/usercamera/Mode\0\0\0\0',b',i\0\0'+struct.pack('>i',0)),(b'/usercamera/Flying\0\0',b',F\0\0')):
            with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as osc:osc.sendto(address+payload,('127.0.0.1',self.osc_in()))
        done['osc']={'camera_mode':0,'camera_flying':False}
        done['menus']=self.close_menus(v)
        done['avatar_moved_since_launch']=self.j.get('moved',False)
        return done

    def press_left_y(self):
        with self.guard:
            if kernel.WaitForSingleObject(self.mutex,1000)!=0:raise RuntimeError('IPC mutex timeout')
            try:self.shared.devices[1].inputs[14]=1
            finally:kernel.ReleaseMutex(self.mutex)
            self.stop.wait(.15)
            if kernel.WaitForSingleObject(self.mutex,1000)!=0:raise RuntimeError('IPC mutex timeout')
            try:self.shared.devices[1].inputs[14]=0
            finally:kernel.ReleaseMutex(self.mutex)
        time.sleep(2)

    def panel(self,name):
        """Share of VRChat-menu panel pixels (its dark navy) where the Quick Menu shows with the start poses."""
        prefix=ROOT/'neutral'/name;prefix.parent.mkdir(exist_ok=True)
        result=run_probe([str(ROOT/'probe.exe'),'capture',str(prefix)])
        if result.returncode:raise RuntimeError(result.stderr)
        return menu_panel_share(str(prefix)+'-left.png')

    def close_menus(self,v,tries=3):
        """Main menu: VRChat's log says ("Immobile status changed to"); a short left Y press toggles it. Quick Menu: not
        in the log, so with the start poses one Y press is made and two eye captures compared: the one showing VRChat's
        panel is the open state (measured 2026-11-13: panel share 0.28 open, 0.00 closed); a press that opened it is
        undone. Returns what was verified."""
        report={}
        state=vrchat_life.menu_open(v['create_time']);presses=0
        while state and presses<tries:
            self.press_left_y();presses+=1
            state=vrchat_life.menu_open(v['create_time'])
        report['main_menu']='no main menu opened since launch' if state is None else ('closed' if not state else 'STILL OPEN')+' (VRChat log)'
        try:
            time.sleep(.5)
            before=self.panel('before');self.press_left_y();after=self.panel('after')
            if before-after>.1:report['quick_menu']=f'was open, closed (panel {before:.2f} -> {after:.2f})'
            elif after-before>.1:
                self.press_left_y();again=self.panel('again')
                report['quick_menu']=(f'was closed (panel {before:.2f}, {after:.2f} after a test press, {again:.2f} after undoing it)'
                                      if after-again>.1 else f'STILL OPEN? panel {before:.2f} -> {after:.2f} -> {again:.2f}')
            else:report['quick_menu']=f'unknown: a Y press changed nothing visible (panel {before:.2f} -> {after:.2f})'
        except Exception as error:report['quick_menu']='unknown: '+str(error)[:200]
        return report

    def end_session(self,reason):
        self.shutdown_reason=reason
        if self.lease['holder']:self.end_turn('shutdown')
        self.eac.write('session_end',reason=reason)
        self.j['ended_reason']=reason;atomic_json(JOURNAL,self.j)
        self.stop.set()

    def tick(self):
        """Every two seconds from the serve loop: stale turns, idle shutdown, the owner taking SteamVR back."""
        now=time.time()
        wants=owner_wants_vr()
        if wants and wants.startswith('the owner'):
            self.headset_since=self.headset_since or now
            if now-self.headset_since<HEADSET_HOLD_S:wants=None
        elif not wants:self.headset_since=None
        if wants:
            YIELD.unlink(missing_ok=True)
            self.j['yielded']=wants
            return self.end_session('yield: '+wants)
        if lease.stale(self.lease['holder'],now):
            self.end_turn('expired')
        # VRChat's own exit is written first: on 2026-12-07 23:04 SteamVR's watchdog aborted vrserver, VRChat quit with it,
        # and the idle end below was the only record ("idle 10 min"), which read as the sandbox closing a running game.
        v=self.vrchat()
        if self.vrchat_seen and not v:
            steamvr=sorted(p['pid'] for p in processes() if p['name'].lower()=='vrserver.exe')
            self.eac.write('vrchat_exited',pid=self.vrchat_seen['pid'],steamvr=steamvr or 'no vrserver running',
                           note='not closed by the sandbox (crash, SteamVR gone or closed in game)')
            self.vrchat_lost=self.vrchat_seen['pid']
        self.vrchat_seen=v
        if lease.idle_expired(self.lease,now) and not v:
            # A running VRChat keeps the session (2026-12-06): an idle shutdown closed it and the next turn paid a launch.
            # The owner taking SteamVR back (above) still ends it.
            lost=getattr(self,'vrchat_lost',None)
            return self.end_session('idle %d min'%(lease.IDLE_S//60)+(', after VRChat %d exited by itself'%lost if lost else ''))

    def handle(self,args):
        action=args.get('action')
        owner,token=args.pop('lease_owner',None),args.pop('lease_token',None)
        now=time.time()
        if action=='status':
            self.record()
            state=self.publish()
            return {**state,'running': processes(), 'devices': [{'position':list(d.p),'rotation':list(d.q),'inputs':list(d.inputs)} for d in self.shared.devices]}
        if action=='acquire':
            owner=args.get('owner') or owner
            if self.shutdown_reason:raise lease.LeaseError('Session is shutting down: '+self.shutdown_reason)
            for _ in range(2):
                result,detail=lease.acquire(self.lease,owner,now)
                if result=='wait' and lease.stale(self.lease['holder'],now):
                    self.end_turn('taken over by '+owner);now=time.time();continue
                break
            if result=='wait':
                self.publish();return {'granted':False,'reason':detail}
            self.grant_file(owner,detail);self.eac.write('turn_start',owner=owner)
            state=self.publish()
            return {'granted':True,'owner':owner,'token':detail,'render':self.render,'vrchat':state['vrchat'],'home':state['home'],'avatar_moved_since_launch':self.j.get('moved',False)}
        if action=='renew':
            lease.renew(self.lease,owner,token,now);return {'renewed':True}
        h=self.lease['holder']
        mine=bool(h) and (owner,token)==(h['owner'],h['token'])
        if action in ('release','stop') and mine:
            return {'released':True,**self.end_turn('released',owner,token)}
        if action=='stop':
            # Older callers ended the whole session with stop; now only a turn ends. With no turn held it is a shutdown.
            if h:raise lease.LeaseError(f"Not your turn: {h['owner']} holds the sandbox")
            self.end_session('stop without a turn');return {'stopping':True}
        if action=='release':
            raise lease.LeaseError('You hold no turn (it may have expired or been taken over)')
        if action=='shutdown':
            if h and not args.get('force') and not mine:
                raise lease.LeaseError(f"{h['owner']} holds the sandbox; only the holder (or --force for recovery) shuts it down")
            if self.vrchat() and not str(args.get('approved') or '').strip():
                raise EacBlocked('a shutdown closes the running VRChat, and the next launch costs an EAC driver install (2026-12-06: '
                                 'DeleteFlag after one too many): it needs --approved "<who told you, why>"; else release your turn')
            self.end_session(args.get('reason') or ('shutdown by '+(owner or 'force')));return {'stopping':True}
        if action=='yield':
            self.j['yielded']='yield command';self.end_session('yield command');return {'stopping':True,'yielded':True}
        lease.check(self.lease,owner,token,action,now)
        try:return self.call(args)
        finally:
            if self.lease['holder']:self.lease['holder']['renewed']=time.time()

    def call(self, args):
        action = args['action']
        if (action=='input' and args.get('input') in ('stick_x','stick_y') and args.get('value')) or action=='motion_capture':
            self.j['moved']=True   # stick locomotion moves the avatar in the world; the next turns are told
        if action == 'neutral':
            return self.neutral()
        if action == 'app_stop':
            h=self.lease['holder'];result=stop_app(h.get('app'));h['app']=None
            self.j.pop('turn_app',None);atomic_json(JOURNAL,self.j);self.publish()
            return {'app':result}
        if action in ('menu','flick','camera'):
            hand=args.get('device','right')
            if hand not in ('left','right'):raise ValueError('controller required')
            slot=1 if hand=='left' else 2
            def inputs(values):
                if kernel.WaitForSingleObject(self.mutex,1000)!=0:raise RuntimeError('IPC mutex timeout')
                try:
                    for index,value in values.items():self.shared.devices[slot].inputs[index]=value
                finally:kernel.ReleaseMutex(self.mutex)
            def flick(stick):
                if len(stick)!=2 or not all(math.isfinite(x) and -1<=x<=1 for x in stick):raise ValueError('stick requires two finite axes in -1..1')
                inputs({2:stick[0],3:stick[1]});self.stop.wait(.25);inputs({2:0,3:0});self.stop.wait(.3)
            button=14 if slot==1 else 10
            with self.guard:
                if action=='flick':flick(args['stick'])
                elif action=='camera':
                    inputs({button:0,2:0,3:0});self.stop.wait(.2)
                    inputs({button:1});self.stop.wait(.9)
                    flick([-.866,.5]);flick([-.951,.309])
                    inputs({button:0})
                else:
                    menu=args['menu']
                    if menu=='wheel':inputs({button:1});self.stop.wait(.8)
                    elif menu=='quick':inputs({button:1});self.stop.wait(.12);inputs({button:0})
                    elif menu=='double':
                        # VRChat's main menu: press, release, gap, press, release on the controller's own clock (two
                        # `quick` calls cannot be timed from outside: each waits for the serve loop).
                        gap=float(args.get('gap_ms',150))/1000
                        if not 0<=gap<=1:raise ValueError('gap_ms must be 0..1000')
                        inputs({button:1});self.stop.wait(.1);inputs({button:0});self.stop.wait(gap)
                        inputs({button:1});self.stop.wait(.1);inputs({button:0})
                    elif menu=='close':inputs({button:0,2:0,3:0})
                    else:raise ValueError('menu must be quick, double, wheel or close')
            return {'commanded':action,'device':hand,'verify':'Inspect a composited eye capture before the next selection.'}
        if action in ('camera_fly','camera_mode'):
            if action=='camera_fly':
                if not isinstance(args.get('enabled'),bool):raise ValueError('enabled must be a boolean')
                address=b'/usercamera/Flying';value=args['enabled']
                payload=b',T\0\0' if value else b',F\0\0'
            else:
                value=args.get('mode')
                if type(value) is not int or not 0<=value<=6:raise ValueError('mode must be an integer 0..6')
                address=b'/usercamera/Mode';payload=b',i\0\0'+struct.pack('>i',value)
            address+=b'\0'*(4-len(address)%4)
            packet=address+payload
            with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as osc:osc.sendto(packet,('127.0.0.1',self.osc_in()))
            return {'requested':value,'address':address.rstrip(b'\0').decode(),'verify':'Read OSCQuery and inspect the camera; a write is not proof.'}
        if action=='app':
            exe=Path(args['app_exe']).resolve()
            if not exe.is_file() or not exe.is_relative_to(ROOT):raise ValueError('app binary must be inside the sandbox root')
            holder=self.lease['holder']
            if holder.get('app') and same_process(holder['app']):raise RuntimeError('Your turn already runs '+holder['app']['exe']+'; app_stop it first')
            logs=Path(args.get('logs') or ROOT/'logs').resolve()
            real=(LOCAL/'Orbiters').resolve()
            if logs==real or logs.is_relative_to(real):raise ValueError("logs must not be the owner's own Orbiters folder")
            install=LOCAL/'Programs/Orbiters - N4N0/orbiters-desktop.exe'
            if not self.j.get('installed_app_stopped'):self.stop_installed_app()
            env=os.environ.copy();env['ORBITERS_VR_SANDBOX_ROOT']=str(Path(__file__).parent.resolve())
            # Never listens beyond loopback: a test build at a new path that binds every interface (mDNS) raises Windows' firewall
            # prompt, which dims and holds the owner's whole screen until he answers it (2026-12-12, 03:56 to 05:00+). Its mDNS
            # answers, without which VRChat never sends it OSC, are made by the sandbox instead (oscannounce, below).
            env['ORBITERS_NO_NETWORK_LISTENING']='1'
            # Nor can it browse mDNS for VRChat's OSCQuery service (its tree: camera values, the worn kit): the sandbox finds that
            # service and writes it to this file, the app's own for this start (an announcer being stopped removes only its own).
            handed=ROOT/'handed'/f'vrchat-oscquery-{secrets.token_hex(4)}.txt';handed.parent.mkdir(parents=True,exist_ok=True)
            env['ORBITERS_VRCHAT_OSCQUERY_FILE']=str(handed)
            # The bridge inside the test program calls sandbox.py with these, so its requests count as this turn's.
            env['ORBITERS_VR_SANDBOX_OWNER']=holder['owner'];env['ORBITERS_VR_SANDBOX_LEASE']=holder['token']
            # The test app's logs stay in the sandbox: the person's own Orbiters logs folder is never written by a test build.
            env['ORBITERS_SANDBOX_LOGS']=str(logs);logs.mkdir(parents=True,exist_ok=True)
            # Its screen's steps beside VRChat's frames, to the microsecond (builds that know it; written anew at each start).
            env['ORBITERS_SCREEN_TRACE']=str(logs/'n4n0-screen-trace.txt')
            # Its account: a stand-in per turn owner, never the owner's own folders (app_account).
            account,stand_ins=app_account(holder['owner']);env.update(stand_ins)
            with (ROOT/'app-out.log').open('a') as out,(ROOT/'app-err.log').open('a') as err:
                proc=subprocess.Popen([str(exe),'--hidden'],env=env,stdout=out,stderr=err,creationflags=subprocess.CREATE_NO_WINDOW,cwd=exe.parent)
            # VRChat finds it through the sandbox's own mDNS answers (oscannounce: this interpreter has a firewall rule; the app may not).
            old=getattr(self,'announcer',None)
            if old:old.stop()
            self.announcer=announce_app(proc.pid,lambda:(v:=self.j and self.vrchat()) and v['pid'],handed)
            app={'pid':proc.pid,'create_time':psutil.Process(proc.pid).create_time(),'exe':str(exe),'logs':str(logs),'account':str(account)}
            holder['app']=app;self.j['turn_app']=app;self.j['app_test_exe']=str(exe);atomic_json(JOURNAL,self.j);self.publish()
            return {'app_pid':proc.pid,'restore':str(install),'logs':str(logs),'account':str(account)}
        if action=='vrchat':
            world,instance,user=args['world_id'],args['instance'],args['user_id']
            if not re.fullmatch(r'wrld_[0-9a-f-]{36}',world) or not re.fullmatch(r'usr_[0-9a-f-]{36}',user):raise ValueError('invalid identity')
            if not re.fullmatch(r'[0-9]+~private\('+re.escape(user)+r'\)~region\((eu|us|use|jp)\)(~nonce\([0-9a-f-]{36}\))?',instance):raise ValueError('only a strict private instance of this account')
            profile=args.get('profile',0)
            if type(profile) is not int or not 0<=profile<=9:raise ValueError('profile must be an integer 0..9')
            url=f'vrchat://launch?ref=orbiters.cc&id={world}:{instance}'
            if self.vrchat():
                raise RuntimeError('VRChat already runs in this shared session: use it. A link sent to a running VRChat only opens '
                                   'its world page (it does not travel), so another world or a fresh spawn needs '
                                   '`sandbox.py acquire --owner <you> --cold`.')
            if any(p['name'].lower()=='vrchat.exe' for p in processes()):raise RuntimeError('A VRChat this session did not start is running')
            refusal=launch_refusal(2)   # a launch may retry once
            if refusal:raise EacBlocked(refusal)
            # osc_default: a profile's account (never the owner's) on VRChat's own OSC ports 9000/9001, for a test app that talks to
            # those (batch 1130 L: the menus' campaign on the Orbiters test account, profile 1).
            return self.launch(url,profile,osc_default=args.get('osc_default') is True)
        if action=='point':
            # Aims a controller so that VRChat's laser goes through one pixel of the left eye picture (a `capture`), then,
            # with click, presses the trigger: the VR stand-in for a mouse click, needing no window focus (nofocus,
            # 2026-11-15). VRChat draws its laser about 64.5 deg below the controller's -Z (measured on its camera's X,
            # done4-camera); `laser_deg` overrides it. Inspect a capture after a point without click: the laser's dot
            # shows where a click would land.
            import geometry
            hand=args.get('device','right')
            if hand not in ('left','right'):raise ValueError('controller required')
            pixel,size=args.get('pixel'),args.get('size')
            if not (isinstance(pixel,list) and isinstance(size,list) and len(pixel)==2 and len(size)==2 and all(isinstance(x,(int,float)) and math.isfinite(x) for x in pixel+size)
                    and 0<=pixel[0]<=size[0] and 0<=pixel[1]<=size[1] and min(size)>0):raise ValueError('pixel [x,y] inside size [w,h] required')
            laser=float(args.get('laser_deg',64.5))
            if not 30<=laser<=80:raise ValueError('laser_deg 30..80')
            result=run_probe([str(ROOT/'probe.exe'),'view'])
            if result.returncode:raise RuntimeError(result.stderr)
            # From where the hand is (or `from`), aiming at `depth` metres along the eye's ray (batch 1130 L: from the eye the laser missed).
            slot=1 if hand=='left' else 2
            at=args.get('from') or list(self.shared.devices[slot].p)
            depth=float(args.get('depth',0.6))
            if not (isinstance(at,list) and len(at)==3 and all(math.isfinite(float(x)) for x in at)) or not 0.1<=depth<=3:raise ValueError('from [x,y,z], depth 0.1..3')
            position,rotation=geometry.pointing_pose(json.loads(result.stdout),pixel,size,{'origin':[0,0,0],'rotate_xyz':[-laser,0,0]},hand=[float(x) for x in at],depth=depth)
            moved=self.call({'action':'pose','device':hand,'position':position,'rotation':rotation,'duration_s':.15})
            if args.get('click'):
                self.stop.wait(.25)
                self.call({'action':'input','device':hand,'input':'trigger','value':1,'duration_s':.15})
                self.stop.wait(.3)
            return {'pointed':moved,'clicked':bool(args.get('click')),'laser_deg':laser,'verify':'Capture again: the page should have changed (or, without click, the laser dot shows the target).'}
        if action=='motion_capture':
            seconds=float(args.get('duration_s',0));frames=args.get('frames',24)
            target=args.get('position');rotation=args.get('rotation')
            if args.get('device') not in ('head','left','right') or not 0<seconds<=30 or type(frames) is not int or not 3<=frames<=80:
                raise ValueError('motion capture requires device, duration 0..30 and frames 3..80')
            if target is not None and (len(target)!=3 or not all(math.isfinite(float(x)) for x in target)):raise ValueError('finite position[3] required')
            if rotation is not None and (len(rotation)!=4 or not all(math.isfinite(float(x)) for x in rotation) or sum(x*x for x in rotation)<1e-8):raise ValueError('finite nonzero quaternion[4] required')
            prefix=Path(args['output_prefix']).resolve();prefix.parent.mkdir(parents=True,exist_ok=True)
            if shutil.disk_usage(prefix.parent).free<512*1024*1024:raise RuntimeError('Insufficient capture space')
            with Path(str(prefix)+'-probe-error.log').open('w') as errors:
                child=subprocess.Popen([str(ROOT/'motion-probe.exe'),str(prefix),str(frames),str(seconds)],stdout=subprocess.PIPE,stderr=errors,text=True,creationflags=subprocess.CREATE_NO_WINDOW)
                ready=queue.Queue()
                def drain():
                    ready.put(child.stdout.readline())
                    for _ in child.stdout:pass
                reader=threading.Thread(target=drain,daemon=True);reader.start()
                try:
                    if json.loads(ready.get(timeout=15))!={'ready':True}:raise RuntimeError('Motion capture did not become ready')
                    command={k:v for k,v in args.items() if k in ('device','position','rotation','duration_s')};command['action']='pose'
                    began=time.perf_counter();result=self.call(command);ended=time.perf_counter()
                    atomic_json(Path(str(prefix)+'-command.json'),{'command':command,'began_qpc':began,'ended_qpc':ended})
                    if child.wait(timeout=seconds+30):raise RuntimeError('Motion probe failed; inspect its error log')
                    reader.join(timeout=2)
                finally:
                    if child.poll() is None:child.terminate();child.wait(timeout=10)
            manifest=Path(str(prefix)+'-motion.jsonl')
            samples=[json.loads(line) for line in manifest.read_text().splitlines()]
            return {'motion':result,'manifest':str(manifest),'samples':len(samples),'command':str(prefix)+'-command.json'}
        if action in ('capture','overlays','devices','view'):
            command=[str(ROOT/'probe.exe'),action]
            if action=='capture':
                prefix=Path(args['output_prefix']).resolve()
                prefix.parent.mkdir(parents=True,exist_ok=True)
                command.append(str(prefix))
            elif action=='overlays':
                keys=args.get('overlay_keys')
                if keys is None:
                    source=(Path(__file__).parents[2]/'crates/orbiters-desktop/src/overlay/orbit/zones.rs').read_text(encoding='utf-8')
                    enum=source.split('pub enum Zone {',1)[1].split('\n}',1)[0]
                    keys=['cc.orbiters.desktop.orbit.'+name for name in re.findall(r'^\s+([A-Z]\w*),',enum,re.M)]
                command.extend(keys)
            result=run_probe(command)
            if result.returncode:raise RuntimeError(result.stderr)
            data=json.loads(result.stdout)
            if action=='capture':return {'eyes':data,'paths':[str(prefix)+'-left.png',str(prefix)+'-right.png'],'timestamp':time.time()}
            return data
        slot = {'head':0,'left':1,'right':2}[args.get('device','head')]
        with self.guard:
            d = self.shared.devices[slot]
            if action == 'pose':
                target = args.get('position',list(d.p))
                q = args.get('rotation',list(d.q)) # quaternion w,x,y,z
                seconds = float(args.get('duration_s',0))
                if len(target)!=3 or len(q)!=4 or not all(math.isfinite(float(x)) for x in target+q) or not 0<=seconds<=30:
                    raise ValueError('finite position[3], quaternion[w,x,y,z], duration 0..30 required')
                q=unit_rotation(q)
                p0,q0=list(d.p),list(d.q)
                if sum(a*b for a,b in zip(q,q0))<0:q=[-x for x in q]
                start=time.monotonic()
                while True:
                    t=1 if not seconds else min(1,(time.monotonic()-start)/seconds)
                    t=t*t*(3-2*t)
                    r=[a+(b-a)*t for a,b in zip(q0,q)]; n=math.sqrt(sum(x*x for x in r))
                    if kernel.WaitForSingleObject(self.mutex,1000)!=0:raise RuntimeError('IPC mutex timeout')
                    try:d.p[:]=[a+(b-a)*t for a,b in zip(p0,target)];d.q[:]=[x/n for x in r]
                    finally:kernel.ReleaseMutex(self.mutex)
                    if t>=1 or self.stop.is_set():break
                    time.sleep(1/144)
                return {'position':list(d.p),'rotation':list(d.q)}
            if action == 'input':
                names=['trigger','grip','stick_x','stick_y','trigger_touch','grip_touch','stick_click','stick_touch','a','a_touch','b','b_touch','x','x_touch','y','y_touch','menu','menu_touch','thumbrest','trigger_click']
                index=names.index(args['input']);value=float(args['value'])
                duration=float(args.get('duration_s',0))
                if slot==0 or not math.isfinite(value) or not (-1 if index in [2,3] else 0)<=value<=1 or not 0<=duration<=10:raise ValueError('invalid controller input/duration')
                if kernel.WaitForSingleObject(self.mutex,1000)!=0:raise RuntimeError('IPC mutex timeout')
                try:
                    d.inputs[index]=value
                    if index==0:d.inputs[19]=float(value>=.55);d.inputs[4]=float(value>0)
                finally:kernel.ReleaseMutex(self.mutex)
                if duration:
                    self.stop.wait(duration)
                    if kernel.WaitForSingleObject(self.mutex,1000)!=0:raise RuntimeError('IPC mutex timeout')
                    try:
                        d.inputs[index]=0
                        if index==0:d.inputs[19]=0;d.inputs[4]=0
                    finally:kernel.ReleaseMutex(self.mutex)
                return {'device':args['device'],'input':args['input'],'value':value}
        raise ValueError('unknown action')

    def launch(self,url,profile=0,osc_default=False):
        """Cold VRChat start through its EAC launcher, only once anti-cheat is fully idle; the launch is watched
        and a "Launch Error" window of the bootstrapper is detected, logged with the EAC state, closed, and retried
        once after EAC is idle again."""
        launcher=STEAM/'steamapps/common/VRChat/launch.exe'
        error=None
        for attempt in (1,2):
            # Only this session's own launches' error dialogs are closed; anybody else's bootstrapper is left alone (SBX-14).
            waited=vrchat_life.wait_idle(self.eac,'before launch',evidence_dir=ROOT,owned=self.j.setdefault('launches',[]))
            self.j['launch_link']=url;self.j['home_link']=url;atomic_json(JOURNAL,self.j)
            sampler=vrchat_life.Sampler(self.eac,'launch',120)
            began=time.time()
            self.eac.write('vrchat_launch',attempt=attempt,eac_idle_wait_s=waited,instance=url.split('id=',1)[1],steamvr=any(p['name'].lower()=='vrserver.exe' for p in processes()))
            # --profile=0 (the default, the owner's account) named: launch.exe hands a bare link to a VRChat already running
            # (a bridge session started first owns VRChat's link pipe) instead of starting one; with --profile it always starts.
            # A profile of its own (a bridge session's account) gets that profile's OSC ports, as the bridge gives them.
            own_ports=profile and not osc_default
            osc=[f'--osc={9000+10*profile}:127.0.0.1:{9001+10*profile}'] if own_ports else []
            self.j['osc_in']=9000+10*profile if own_ports else 9000;self.j['profile']=profile;atomic_json(JOURNAL,self.j)
            if 'vrchat_window' not in self.j:
                # Before the first launch of the session: what VRChat's own window settings were (restore puts them back).
                try:self.j['vrchat_window']=read_vrchat_window();atomic_json(JOURNAL,self.j)
                except OSError as error:self.eac.write('vrchat_window_not_saved',error=str(error))
            before=time.time()-1   # a lower bound of launch.exe's creation time, even if it has already exited
            proc=subprocess.Popen([str(launcher),url,f'--profile={profile}',*osc,'-screen-fullscreen','0','-screen-width','1280','-screen-height','720'],creationflags=subprocess.CREATE_NO_WINDOW)
            self.j.setdefault('launches',[]).append({'pid':proc.pid,'create_time':before});atomic_json(JOURNAL,self.j)
            error=None
            try:
                while time.time()-began<120:
                    self.record()
                    v=self.vrchat()
                    if v:
                        self.eac.write('vrchat_started',pid=v['pid'],after_s=round(v['create_time']-began,1))
                        self.vrchat_seen=v
                        self.j['moved']=False;atomic_json(JOURNAL,self.j)
                        return {'launch_pid':proc.pid,'vrchat_pid':v['pid'],'url':url,'mode':'SteamVR auto-detection; no --no-vr','attempt':attempt}
                    error=vrchat_life.close_error_windows(self.eac,ROOT,owned=self.j['launches'])
                    if error:break
                    time.sleep(1)
            finally:sampler.stop()
            if not error:
                self.eac.write('vrchat_launch_timeout',**vrchat_life.snapshot())
                raise RuntimeError('VRChat did not start within 120 s; EAC state in '+str(EAC_LOG))
            self.eac.write('vrchat_launch_failed',attempt=attempt,windows=error)
            time.sleep(30)
        raise RuntimeError('EAC showed "Launch Error" twice (pictures: '+json.dumps(error)+'); state in '+str(EAC_LOG))

def serve(owner=None,stream='shared',keep_app=False):
    s=Session()
    try:
        s.start(stream,keep_app)
        if owner:
            result,token=lease.acquire(s.lease,owner,time.time())
            if result=='granted':s.grant_file(owner,token);s.eac.write('turn_start',owner=owner);s.publish()
        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self,*args):pass
            def do_POST(self):
                if self.headers.get('Authorization')!='Bearer '+s.j['token']:
                    self.send_error(403);return
                try:
                    n=int(self.headers.get('Content-Length','0'))
                    if not 0<n<=65536:raise ValueError('body size')
                    answer=s.handle(json.loads(self.rfile.read(n)))
                    data=json.dumps(answer).encode();self.send_response(200)
                except Exception as e:
                    data=json.dumps({'error':str(e),'kind':type(e).__name__}).encode();self.send_response(400)
                self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(data)));self.end_headers();self.wfile.write(data)
        server=http.server.HTTPServer(('127.0.0.1',PORT),Handler)
        server.timeout=.25
        last=0
        while not s.stop.is_set():
            server.handle_request()
            if time.monotonic()-last>=2:
                last=time.monotonic();s.record();s.tick()
        server.server_close()
    finally:
        if s.j and JOURNAL.exists():
            s.record();print(json.dumps(restore()),flush=True)
            s.lease['holder']=None;s.publish()

def restore_orphan(by='restore-orphan'):
    """The scheduled task's repair (every 5 minutes and at logon): restores a session whose controller is gone. A live
    session is never touched. Never raises: a refusal or failure is written to orphan.log and RESTORE-NEEDED.txt."""
    session='?'
    try:
        j=read_journal()
        if j is None:return {'nothing':'no journal'}
        session=j.get('session','?')
        if j.get('restored'):
            note_restored(session,by)
            return {'nothing':'restored','stale_lock_removed':True} if clear_stale_lock(by) else {'nothing':'restored'}
        if j.get('owner_create_time') and same_process({'pid':j['pid'],'create_time':j['owner_create_time']}):return {'nothing':'live session'}
        result=restore_session(session)
        if result.get('restored'):note_restored(session,by)
        clear_stale_lock(by)
        return result
    except Exception as error:
        why=f'{type(error).__name__}: {error}'
        try:note_unrestored(session,why,by)
        except OSError:pass
        return {'restored':False,'error':why}

def lease_args(owner=None):
    """(owner, token) for a request: the test program's environment, else that owner's saved token."""
    env_owner=os.environ.get('ORBITERS_VR_SANDBOX_OWNER')
    owner=owner or env_owner
    token=os.environ.get('ORBITERS_VR_SANDBOX_LEASE') if owner and owner==env_owner else None
    if owner and not token:
        try:token=json.loads(owner_file(owner).read_text())['token']
        except (OSError,ValueError,KeyError):pass
    return owner,token

def remote(args,journal=None,owner=None,timeout=None):
    j=read_journal() if journal is None else journal
    if j is None:raise RuntimeError('No sandbox session journal')
    args=dict(args)
    if args.get('action')!='status':
        o,t=lease_args(owner)
        if o:args.setdefault('lease_owner',o)
        if t:args.setdefault('lease_token',t)
    slow={'app':90,'release':120,'stop':120,'acquire':180,'vrchat':480,'neutral':60,'app_stop':60}
    req=urllib.request.Request(f'http://127.0.0.1:{PORT}/',data=json.dumps(args).encode(),headers={'Authorization':'Bearer '+j['token'],'Content-Type':'application/json'})
    try:
        with urllib.request.urlopen(req,timeout=timeout or slow.get(args.get('action'),40)) as r:return json.load(r)
    except urllib.error.HTTPError as error:
        body=error.read()
        try:message=json.loads(body)['error']
        except Exception:message=body.decode(errors='replace')
        raise RuntimeError(message) from None

def lock_holder_alive(lock):
    """The lock's holder still runs: the same pid with the same creation time, or, for a lock without one (older
    scripts), a process with that pid that already existed when the lock was written."""
    try:p=psutil.Process(int(lock['pid']))
    except (psutil.Error,KeyError,ValueError,TypeError):return False
    try:
        if process_dead(p):return False
        if lock.get('owner_create_time') is not None:return p.create_time()==lock['owner_create_time']
        return p.create_time()<=float(lock.get('time',0))+1
    except psutil.Error:return False

def clear_stale_lock(by, now=None):
    """SBX-7: removes steamvr.lock when its holder is gone and nothing of its session is left to restore (its journal is
    restored, belongs to another session, or was never written). A lock whose session's journal is unrestored stays:
    the restore removes it. True when removed."""
    now=time.time() if now is None else now
    try:raw=LOCK.read_text(encoding='utf-8')
    except FileNotFoundError:return False
    try:
        lock=json.loads(raw)
        if not isinstance(lock,dict):raise ValueError('not an object')
    except ValueError:
        # Killed while writing it: no holder named. Only once it is old and no controller runs.
        if now-LOCK.stat().st_mtime<120 or controller_alive():return False
        lock={}
    if lock and lock_holder_alive(lock):return False
    try:j=read_journal()
    except JournalUnreadable:return False
    if j and j.get('session')==lock.get('session') and not j.get('restored'):return False
    if not lock and j and not j.get('restored'):return False
    LOCK.unlink(missing_ok=True)
    line=time.strftime('%Y-%m-%d %H:%M:%S')+f" {by}: removed a stale steamvr.lock (holder gone, nothing to restore): {raw.strip()[:300]}\n"
    ROOT.mkdir(parents=True,exist_ok=True)
    with ORPHAN_LOG.open('a',encoding='utf-8') as log:log.write(line)
    vrchat_life.Log(EAC_LOG).write('stale_lock_removed',by=by,lock=raw.strip()[:300])
    return True

def unrestored_session():
    """Why a new session may not start: a journal not restored whose controller is gone ('' when none)."""
    try:
        j=read_journal()
        if j is None:return ''
    except JournalUnreadable as error:return str(error)
    if j.get('restored'):return ''
    if j.get('owner_create_time') and same_process({'pid':j['pid'],'create_time':j['owner_create_time']}):return ''
    detail=MARKER.read_text(encoding='utf-8',errors='replace').strip() if MARKER.exists() else f"session {j.get('session')}"
    return detail

def controller_alive():
    """The live controller's journal, or None."""
    try:j=read_journal()
    except JournalUnreadable:return None
    if j is None:return None
    if j.get('restored') or not j.get('owner_create_time'):return None
    return j if same_process({'pid':j['pid'],'create_time':j['owner_create_time']}) else None

def detached(command,out=None,err=None):
    """Starts `command` outside the caller's process tree and job: the shared controller and its watcher must outlive
    the agent that happened to start them (on 2026-11-13 a stopped agent task took a live session down with it, its
    controller being that task's child). A short-lived python in between exits at once, so a tree kill of the caller
    cannot reach them. Returns that program's pid."""
    helper=[sys.executable,__file__,'spawn',json.dumps({'command':command,'out':out,'err':err})]
    result=subprocess.run(helper,capture_output=True,text=True,timeout=30,creationflags=subprocess.CREATE_NO_WINDOW)
    if result.returncode:raise RuntimeError('Could not start detached: '+result.stderr[-800:])
    return int(result.stdout.strip())

def spawn(spec):
    flags=0x00000008|0x00000200   # DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
    out=open(spec['out'],'a') if spec.get('out') else subprocess.DEVNULL
    err=open(spec['err'],'a') if spec.get('err') else subprocess.DEVNULL
    try:child=subprocess.Popen(spec['command'],stdout=out,stderr=err,stdin=subprocess.DEVNULL,creationflags=flags|0x01000000)  # + BREAKAWAY_FROM_JOB
    except OSError:child=subprocess.Popen(spec['command'],stdout=out,stderr=err,stdin=subprocess.DEVNULL,creationflags=flags)  # the job forbids breakaway
    print(child.pid,flush=True)

def start_controller(owner=None,keep_app=False):
    ROOT.mkdir(parents=True,exist_ok=True)
    command=[sys.executable,__file__,'start']+(['--owner',owner] if owner else [])+(['--keep-app'] if keep_app else [])
    with (ROOT/'server-err.log').open('a') as err:err.write('\n'+time.strftime('%Y-%m-%d %H:%M:%S')+' start '+(owner or '')+'\n')
    child=psutil.Process(detached(command,str(ROOT/'server-out.log'),str(ROOT/'server-err.log')))
    deadline=time.monotonic()+45
    while True:
        if not child.is_running() or child.status()==psutil.STATUS_ZOMBIE:raise RuntimeError('Sandbox did not start: '+(ROOT/'server-err.log').read_text()[-1500:])
        try:return remote({'action':'status'})
        except Exception:
            if time.monotonic()>deadline:raise RuntimeError('Sandbox startup timeout; inspect logs and restore')
            time.sleep(.25)

def wait_gone(j,timeout=480):
    deadline=time.monotonic()+timeout
    while same_process({'pid':j['pid'],'create_time':j['owner_create_time']}):
        if time.monotonic()>deadline:raise RuntimeError('Session did not finish shutting down; inspect server-err.log')
        time.sleep(.5)

def release_turn(owner):
    return remote({'action':'release'},owner=owner)

def parse_render(text):
    if text in (None,''):return None
    if text=='default':return list(DEFAULT_RENDER)
    w,h=(int(x) for x in text.lower().replace(' ','x').split('x'))
    if not (256<=w<=4096 and 256<=h<=4096):raise ValueError('render must be WxH within 256..4096')
    return [w,h]

def write_render(size):
    if size==DEFAULT_RENDER:RENDER.unlink(missing_ok=True)
    else:RENDER.write_text(f'{size[0]} {size[1]}\n')

def acquire_turn(owner,wait_s=3600,render=None,cold=False,app=None,logs=None,say=print,keep_app=False,cold_approved=None):
    """Takes a turn on the shared session, starting the session if none runs. Waits (polling) for its turn and for
    the owner's own VR use to end. A different render size or cold=True restarts SteamVR and VRChat: the driver
    reads the render size once, when SteamVR loads it.
    EAC first (2026-12-06): with its driver service marked for deletion nothing starts (EacBlocked). A cold restart (or a
    render change, which is one) closes VRChat: it needs `cold_approved` (who told you, and why) and the launch budget."""
    if eac_marked_for_deletion():
        raise EacBlocked('EAC marked for deletion: reboot needed (DeleteFlag 1; every VRChat launch fails 30005). Nothing was started.')
    if cold:
        if not (cold_approved or '').strip():
            raise EacBlocked('a cold restart closes VRChat and costs an EAC launch: it needs --cold-approved "<who told you, why>" '
                             '(the orchestrator decides; nobody cold-restarts on their own)')
        refusal=launch_refusal()
        if refusal:raise EacBlocked(refusal)
    deadline=time.monotonic()+wait_s
    last_reason=None
    while True:
        reason=None
        j=controller_alive()
        if j is None:
            foreign=processes()
            wants=owner_wants_vr()
            dead=unrestored_session()
            if dead:reason=('A previous sandbox session was not restored; no new session starts until it is (the watcher and the '
                            'scheduled task keep trying). '+dead)
            elif foreign:reason='VR is in use outside the shared session (the owner, or an older sandbox script): '+', '.join(sorted({p['name'] for p in foreign}))
            elif wants:reason='Not starting: '+wants
            elif LOCK.exists() and not clear_stale_lock('acquire'):reason='A sandbox lock exists without a live shared controller (an older script, or a restore in progress): '+LOCK.read_text()
            else:
                if render:write_render(render)
                try:
                    start_controller(owner,keep_app)
                    render=cold=None  # a fresh session already has them
                    continue
                except RuntimeError as error:reason=str(error)
        elif not j.get('shared'):
            reason='An older sandbox script holds SteamVR (stream '+json.loads(LOCK.read_text()).get('stream','?')+'); waiting for its restore'
        else:
            try:answer=remote({'action':'acquire','owner':owner},journal=j,owner=owner)
            except (OSError,urllib.error.URLError) as error:answer={'granted':False,'reason':'controller busy: '+str(error)}
            except RuntimeError as error:answer={'granted':False,'reason':str(error)}
            if answer.get('granted'):
                if not cold and render and answer['render']!=render:
                    # another render restarts SteamVR and closes VRChat: the same rule as a cold restart
                    refusal=None if (cold_approved or '').strip() else ('a render change restarts the session and closes VRChat: '
                                                                         'it needs --cold-approved "<who told you, why>"')
                    refusal=refusal or launch_refusal()
                    if refusal:
                        try:remote({'action':'release'},journal=j,owner=owner)
                        except Exception:pass
                        raise EacBlocked(f"render {answer['render']} -> {render} refused: {refusal}")
                if cold or (render and answer['render']!=render):
                    say(json.dumps({'restarting':'cold start requested' if cold else f"render {answer['render']} -> {render}"}),flush=True)
                    remote({'action':'shutdown','reason':'cold restart for '+owner,'approved':cold_approved or 'render change'},journal=j,owner=owner)
                    wait_gone(j)
                    cold=False
                    continue
                if app:
                    answer['app']=remote({'action':'app','app_exe':app,**({'logs':logs} if logs else {})},journal=j,owner=owner)
                answer.pop('token',None)
                return answer
            reason=answer['reason']
        if reason!=last_reason:say(json.dumps({'waiting':reason}),flush=True);last_reason=reason
        if time.monotonic()>deadline:raise RuntimeError('No turn within %d s: %s'%(wait_s,reason))
        time.sleep(5)

COMMANDS=('start','acquire','yield','restore-orphan','install-restore-task','restore','status','release','renew','shutdown',
          'neutral','app_stop','call','request','stop')

def refresh_restorer():
    """At each session start the scheduled task's restorer becomes this session's code, the one that reads its journal
    (SBX-8). A copy that does not start is never installed; a failure here never stops the session."""
    if Path(__file__).resolve().parent==(ROOT/'restorer').resolve():return 'running from the restorer'
    try:restore_task.install_restorer(Path(__file__).parent,ROOT/'restorer');return 'refreshed'
    except Exception as error:
        vrchat_life.Log(EAC_LOG).write('restorer_not_refreshed',error=str(error)[:500]);return 'kept: '+str(error)[:200]

def main(argv):
    if argv and argv[0]=='spawn':spawn(json.loads(argv[1]));return
    if argv and argv[0]=='selftest':print('selftest ok');return     # the restorer copy imports (restore_task.install_restorer)
    if argv and argv[0]=='watch':
        watch({'pid':int(argv[1]),'create_time':float(argv[2])},argv[3])
        return
    import argparse
    parser=argparse.ArgumentParser(prog='sandbox.py')
    parser.add_argument('command',choices=COMMANDS,metavar='command')
    parser.add_argument('json',nargs='?')
    parser.add_argument('--owner')
    parser.add_argument('--wait',type=float,default=3600)
    parser.add_argument('--render')
    parser.add_argument('--cold',action='store_true')
    parser.add_argument('--cold-approved',help='who told you to cold-restart (closes VRChat; costs an EAC launch), and why')
    parser.add_argument('--approved',help='shutdown with VRChat running: who told you, and why')
    parser.add_argument('--app')
    parser.add_argument('--logs')
    parser.add_argument('--force',action='store_true')
    parser.add_argument('--task-log',action='store_true',help='restore-orphan from the scheduled task: one line per run in restore-task.log')
    parser.add_argument('--keep-app',action='store_true',help="leave the person's installed Orbiters running (its bridge drives a VR session)")
    a=parser.parse_intermixed_args(argv)
    cmd=a.command
    if cmd in ('call','release','renew','shutdown','neutral','app_stop') and not controller_alive():
        raise SystemExit('No shared sandbox session runs; take a turn first: python bridge/vr-sandbox/sandbox.py acquire --owner <stream>')
    if cmd=='start':serve(owner=a.owner,stream=a.owner or 'shared',keep_app=a.keep_app);return
    if cmd=='acquire':
        if not a.owner:raise SystemExit('acquire needs --owner <stream>')
        try:print(json.dumps(acquire_turn(a.owner,a.wait,parse_render(a.render),a.cold,a.app,a.logs,keep_app=a.keep_app,cold_approved=a.cold_approved)))
        except EacBlocked as error:raise SystemExit('NOT READY: '+str(error))
        return
    if cmd=='yield':
        YIELD.parent.mkdir(parents=True,exist_ok=True);YIELD.write_text(time.strftime('%Y-%m-%d %H:%M:%S'))
        j=controller_alive()
        if j:
            try:remote({'action':'yield'},journal=j)
            except Exception:pass
            wait_gone(j)
        YIELD.unlink(missing_ok=True)
        print(json.dumps({'yielded':True,'vr_processes_left':[p['name'] for p in processes()]}));return
    if cmd=='restore-orphan':
        # Run every few minutes by the scheduled task "Orbiters VR sandbox restore": the watcher started with a session
        # dies with it when every python is killed at once (2026-11-16: the owner's SteamVR stayed forced on the sandbox headset).
        # Acts only when the session's controller is gone; a live session is never touched.
        if a.task_log:
            try:result=restore_orphan('task')
            except BaseException as error:result={'error':f'{type(error).__name__}: {error}'}
            restore_task.log_run(ROOT/'restore-task.log',time.strftime('%Y-%m-%d %H:%M:%S ')+f'{Path(__file__).resolve()} '+json.dumps(result))
            return
        print(json.dumps(restore_orphan()));return
    if cmd=='install-restore-task':
        # Does not create the task: copies the restorer, writes the XML and prints the command for a person (SBX-8).
        restorer=restore_task.install_restorer(Path(__file__).parent,ROOT/'restorer')
        user=os.environ.get('USERDOMAIN','.')+'\\'+os.environ.get('USERNAME','')
        command=restore_task.write_task(ROOT/'restore-task.xml',sys.executable,restorer,user)
        print(json.dumps({'restorer':str(restorer),'xml':str(ROOT/'restore-task.xml'),'run':command}));return
    if cmd=='restore':
        j=controller_alive()
        if j and not a.force:
            holder=remote({'action':'status'},journal=j)['lease']['holder']
            if holder and holder['owner']!=a.owner:
                raise SystemExit(f"{holder['owner']} holds the shared session: end your own turn with `release --owner`, "
                                 "or wait. restore --force is for recovery only.")
        print(json.dumps(restore()));return
    if cmd=='status':
        j=controller_alive()
        print(json.dumps(remote({'action':'status'},journal=j) if j else {'session':None,'lock':LOCK.read_text() if LOCK.exists() else None,'vr_processes':processes()}));return
    if cmd=='release':print(json.dumps(release_turn(a.owner)));return
    if cmd in ('renew','shutdown','neutral','app_stop'):
        args={'action':cmd}
        if a.force:args['force']=True
        if cmd=='shutdown' and a.approved:args['approved']=a.approved
        print(json.dumps(remote(args,owner=a.owner)));return
    if cmd=='call':print(json.dumps(remote(json.loads(a.json),owner=a.owner)));return
    if cmd=='request':
        # The bridge's path (bridge/orbiters-bridge/src/sandbox.rs): owner and token come from the test
        # program's environment, set by the `app` action.
        args=json.loads(a.json);action=args['action']
        if action=='restore':answer=restore()
        elif action=='start':answer=acquire_turn(lease_args()[0] or a.owner or 'mcp',wait_s=30)
        else:answer=remote(args)
        print(json.dumps(answer));return
    if cmd=='stop':print(json.dumps(remote({'action':cmd},owner=a.owner)));return   # older callers' end of a turn

if __name__=='__main__':main(sys.argv[1:])
