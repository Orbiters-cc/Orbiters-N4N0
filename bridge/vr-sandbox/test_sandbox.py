import hashlib
import json
from pathlib import Path
import tempfile
import threading
import unittest
from unittest.mock import patch
import sandbox_testbase  # first: every machine path into a temp folder
import sandbox

class RestartTests(unittest.TestCase):
    EXE='C:/P/orbiters-desktop.exe'
    def test_the_service_comes_back_with_its_own_arguments(self):
        plain=sandbox.service_args([[self.EXE,'--window','--parent','4'],[self.EXE]])
        self.assertEqual(plain,[])
        self.assertEqual(sandbox.restart_commands({'app_restore_exe':self.EXE,'app_restore_args':plain,'app_was_visible':False}),[[self.EXE]])
        hidden=sandbox.service_args([[self.EXE,'--hidden']])
        self.assertEqual(sandbox.restart_commands({'app_restore_exe':self.EXE,'app_restore_args':hidden,'app_was_visible':False}),[[self.EXE,'--hidden']])

    def test_a_hidden_service_with_its_window_open_gets_its_window_back(self):
        j={'app_restore_exe':self.EXE,'app_restore_args':['--hidden'],'app_was_visible':True}
        self.assertEqual(sandbox.restart_commands(j),[[self.EXE,'--hidden'],[self.EXE,'--show']])

    def test_a_journal_without_recorded_arguments_keeps_the_earlier_rule(self):
        self.assertEqual(sandbox.restart_commands({'app_restore_exe':self.EXE,'app_was_visible':False}),[[self.EXE,'--hidden']])
        self.assertEqual(sandbox.restart_commands({'app_restore_exe':self.EXE,'app_was_visible':True}),[[self.EXE]])
        self.assertIsNone(sandbox.service_args([[self.EXE,'--window']]))

class AppComesBackTests(unittest.TestCase):
    """2026-12-12: a start gave up while the person's app was still quitting; its restart was lost and every retried start
    recorded nothing, so the app stayed off 24 minutes."""
    EXE='C:/P/orbiters-desktop.exe'
    BEFORE={'session':'s1','created':1000.0,'app_restore_exe':EXE,'app_restore_args':['--page','Home'],'app_was_visible':True}

    def test_a_retried_start_keeps_the_record_of_the_app_an_earlier_start_stopped(self):
        got=sandbox.app_record([],[],False,self.EXE,dict(self.BEFORE),1300.0)
        self.assertEqual((got['app_restore_exe'],got['app_restore_args'],got['app_was_visible'],got['app_inherited_from']),
                         (self.EXE,['--page','Home'],True,'s1'))

    def test_nothing_is_inherited_once_the_app_came_back_or_long_after(self):
        came_back=dict(self.BEFORE,app_restart={'running':True})
        self.assertIsNone(sandbox.app_record([],[],False,self.EXE,came_back,1300.0)['app_restore_exe'])
        self.assertIsNone(sandbox.app_record([],[],False,self.EXE,dict(self.BEFORE),1000.0+sandbox.INHERIT_APP_S+1)['app_restore_exe'])
        self.assertIsNone(sandbox.app_record([],[],False,self.EXE,None,1300.0)['app_restore_exe'])

    def test_a_running_app_is_recorded_as_it_runs(self):
        got=sandbox.app_record(['p'],[[self.EXE,'--hidden']],True,self.EXE,dict(self.BEFORE),1300.0)
        self.assertEqual((got['app_restore_args'],got['app_was_visible']),(['--hidden'],True))
        self.assertNotIn('app_inherited_from',got)

    def run_restart(self,quitting_for,service_after_launches):
        t=[0.0];launched=[]
        def clock():return t[0]
        def sleep(s):t[0]+=s
        def quitting():return 1 if t[0]<quitting_for else 0
        def running():return len(launched)>=service_after_launches>0
        result=sandbox.restart_app({'app_restore_exe':self.EXE,'app_restore_args':[]},quitting,running,launched.append,sleep=sleep,clock=clock)
        return result,launched,t

    def test_the_restart_waits_for_the_old_instance_to_quit_then_proves_the_service_runs(self):
        result,launched,t=self.run_restart(quitting_for=25,service_after_launches=1)
        self.assertEqual(result,{'running':True,'launched':1,'old_left':0})
        self.assertGreaterEqual(t[0],25)   # nothing launched while the old one quit
        self.assertEqual(launched,[[self.EXE]])

    def test_a_restart_that_never_runs_says_so(self):
        result,launched,_=self.run_restart(quitting_for=0,service_after_launches=0)
        self.assertEqual(result['running'],False)
        self.assertEqual(len(launched),2)

    def test_installed_app_restart_strips_sandbox_env_flags(self):
        cleaned=sandbox.installed_app_env({
            'PATH':'C:\\Windows',
            'ORBITERS_NO_NETWORK_LISTENING':'1',
            'orbiters_vrchat_oscquery_file':'C:\\x\\handed.txt',
            'ORBITERS_VR_SANDBOX_OWNER':'b1218-frame',
            'ORBITERS_SANDBOX_LOGS':'C:\\x\\logs',
            'ORBITERS_KEEP_ME':'ok',
        })
        self.assertEqual(cleaned,{'PATH':'C:\\Windows','ORBITERS_KEEP_ME':'ok'})
        source=Path(sandbox.__file__).read_text(encoding='utf-8')
        self.assertIn('installed_service_running,start_as_the_person)',source)

    def test_the_person_s_app_is_started_by_explorer_with_its_arguments(self):
        ran=[]
        with tempfile.TemporaryDirectory() as folder,patch.object(sandbox,'ROOT',Path(folder)):
            sandbox.start_as_the_person([r"C:\It's here\orbiters-desktop.exe",'--hidden'],run=lambda c,**k:ran.append((c,k)))
        self.assertEqual(ran[1][0][0],'explorer.exe')
        self.assertTrue(ran[1][0][1].endswith('.lnk'))
        self.assertIn("TargetPath='C:\\It''s here\\orbiters-desktop.exe'",ran[0][0][-1])
        self.assertIn("Arguments='--hidden'",ran[0][0][-1])
        self.assertFalse([k for _,kw in ran for k in kw['env'] if k.upper().startswith('ORBITERS_VR_SANDBOX_')])

class SafeModeTests(unittest.TestCase):
    """2026-12-12: SteamVR's watchdog aborted vrserver; the next start said "Found saved crash timestamp ... Using safe mode",
    blocked orbiters_sandbox, and every capture failed "HMD Not Known" (a launch lost)."""
    BLOCKED=("Sat Dec 12 2026 03:08:16.501 [Warning] - Not loading driver orbiters_sandbox because it was blocked by a previous safe mode event\n"
             "Sat Dec 12 2026 03:08:16.501 [Error] - Can't load forced driver orbiters_sandbox\n")
    LOADED="Sat Dec 12 2026 02:09:13.331 [Info] - Loaded server driver orbiters_sandbox (IServerTrackedDeviceProvider_004) from C:\\x\n"

    def test_the_log_says_blocked_loaded_or_not_yet(self):
        self.assertEqual(sandbox.driver_verdict(self.BLOCKED),'blocked')
        self.assertEqual(sandbox.driver_verdict(self.LOADED),'loaded')
        self.assertIsNone(sandbox.driver_verdict('Sat Dec 12 [Info] - starting'))

    def test_the_session_s_settings_turn_safe_mode_off_and_unblock_the_driver(self):
        config={'steamvr':{'forcedDriver':'orbiters_sandbox'},'driver_orbiters_sandbox':{'blocked_by_safe_mode':True,'enable':True},
                'driver_pico':{'blocked_by_safe_mode':True}}
        got=sandbox.unblock_sandbox(config)
        self.assertEqual(got['driver_orbiters_sandbox'],{'enable':True})
        self.assertIs(got['steamvr']['enableSafeMode'],False)
        self.assertEqual(got['steamvr']['forcedDriver'],'orbiters_sandbox')
        self.assertEqual(got['driver_pico'],{'blocked_by_safe_mode':True})   # the owner's own block is not ours to touch

    def run_start(self,logs,earlier=''):
        """start_steamvr with each SteamVR start APPENDING the next of `logs` to vrserver.txt (it keeps one file across starts),
        which holds `earlier` before the first."""
        folder=Path(tempfile.mkdtemp());log=folder/'vrserver.txt';settings=folder/'steamvr.vrsettings'
        settings.write_text(json.dumps({'driver_orbiters_sandbox':{'blocked_by_safe_mode':True,'enable':True}}))
        log.write_text(earlier)
        starts=[]
        def popen(*a,**k):
            with open(log,'a') as f:f.write(logs[len(starts)])
            starts.append(a[0]);return 'proc'
        s=sandbox.Session.__new__(sandbox.Session)
        s.eac=type('E',(),{'write':lambda self,*a,**k:None})()
        with patch.object(sandbox.subprocess,'Popen',popen),patch.object(sandbox,'SETTINGS',settings),\
             patch.object(sandbox.psutil,'process_iter',lambda *a,**k:[]),patch.object(sandbox.time,'sleep',lambda s:None):
            try:return s.start_steamvr(log=log,wait_s=5),starts,json.loads(settings.read_text())
            except RuntimeError as e:return e,starts,json.loads(settings.read_text())

    def test_a_safe_mode_start_is_stopped_unblocked_and_started_once_more(self):
        got,starts,settings=self.run_start([self.BLOCKED,self.LOADED])
        self.assertEqual(got,'proc')
        self.assertEqual(len(starts),2)
        self.assertEqual(settings['driver_orbiters_sandbox'],{'enable':True})

    def test_an_earlier_start_s_block_in_the_same_log_does_not_count(self):
        # 2026-12-12 03:19-03:24: the 03:08 line judged eight good starts "blocked"; each was killed (SteamVR's critical error).
        got,starts,_=self.run_start([self.LOADED],earlier=self.BLOCKED)
        self.assertEqual((got,len(starts)),('proc',1))

    def test_a_clean_start_is_started_once(self):
        got,starts,_=self.run_start([self.LOADED])
        self.assertEqual((got,len(starts)),('proc',1))

    def test_blocked_twice_says_so_plainly(self):
        got,starts,_=self.run_start([self.BLOCKED,self.BLOCKED])
        self.assertIsInstance(got,RuntimeError)
        self.assertIn("Safe Mode blocked the sandbox driver twice",str(got))
        self.assertEqual(len(starts),2)

class SeededSettingsTests(unittest.TestCase):
    """2026-12-12: settings.video.dir (new 12-09) kept the owner's Documents\\Orbiters\\Videos in the seeded copy; the
    preflight then refused the app as not isolated."""
    def test_the_seeded_video_folder_moves_into_the_account(self):
        with tempfile.TemporaryDirectory() as folder:
            account=Path(folder)/'acct';path=sandbox._account_settings(account);path.parent.mkdir(parents=True)
            path.write_text(json.dumps({'sessions_dir':r'C:\Users\someone\Documents\Orbiters\Sessions',
                                        'video':{'dir':r'C:\Users\someone\Documents\Orbiters\Videos','fps':'fps60'}}),encoding='utf-8')
            self.assertIn('outside its account',sandbox.account_settings_problem(account))
            sandbox.settle_account(account)
            settings=json.loads(path.read_text(encoding='utf-8'))
            self.assertEqual(settings['video'],{'dir':str(account/'Documents'/'Orbiters'/'Videos'),'fps':'fps60'})
            self.assertIsNone(sandbox.account_settings_problem(account))

    def test_a_program_of_the_owner_started_with_vr_leaves_the_seeded_copy(self):
        with tempfile.TemporaryDirectory() as folder:
            account=Path(folder)/'acct';path=sandbox._account_settings(account);path.parent.mkdir(parents=True)
            tool=r'C:\Users\someone\AppData\Local\Orbiters\VRCVideoCacher\VRCVideoCacher.exe'
            path.write_text(json.dumps({'vr_start':{'other':1,'tools':[{'id':tool.lower(),'path':tool}]}}),encoding='utf-8')
            self.assertIn('outside its account',sandbox.account_settings_problem(account))
            sandbox.settle_account(account)
            self.assertEqual(json.loads(path.read_text(encoding='utf-8'))['vr_start'],{'other':1,'tools':[]})
            self.assertIsNone(sandbox.account_settings_problem(account))

class JournalTests(unittest.TestCase):
    def test_temporary_windows_reader_does_not_abort_the_session(self):
        with tempfile.TemporaryDirectory() as folder:
            path=Path(folder)/'journal.json';path.write_text('{"session":"old"}')
            replace=sandbox.os.replace
            denied=PermissionError('journal reader holds Windows delete sharing');denied.winerror=5
            attempts=[]
            def sharing_then_replace(source,destination):
                attempts.append(1)
                self.assertEqual(json.loads(path.read_text()),{'session':'old'})
                if len(attempts)<3:raise denied
                replace(source,destination)
            with patch.object(sandbox.os,'replace',side_effect=sharing_then_replace),patch.object(sandbox.time,'sleep'):
                sandbox.atomic_json(path,{'session':'new'})
            self.assertEqual(json.loads(path.read_text()),{'session':'new'})
            self.assertEqual(len(attempts),3)

    def test_persistent_windows_sharing_failure_preserves_previous_journal(self):
        with tempfile.TemporaryDirectory() as folder:
            path=Path(folder)/'journal.json';original=b'{"session":"old"}';path.write_bytes(original)
            denied=PermissionError('persistent sharing violation');denied.winerror=32
            with patch.object(sandbox.os,'replace',side_effect=denied) as replace,patch.object(sandbox.time,'sleep'):
                with self.assertRaises(PermissionError):sandbox.atomic_json(path,{'session':'new'})
            self.assertEqual(replace.call_count,20)
            self.assertEqual(path.read_bytes(),original)
            self.assertFalse(path.with_suffix('.tmp').exists())

class RotationTests(unittest.TestCase):
    def test_half_turn_uses_continuous_representation_without_changing_orientation(self):
        import math
        for raw in [[0,1,0,0],[0,0,.9238795325,.3826834324],[0,0,-.9238795325,-.3826834324]]:
            q=sandbox.unit_rotation(raw);n=math.sqrt(sum(x*x for x in raw));expected=[x/n for x in raw]
            self.assertNotEqual(q[0],0)
            self.assertLess(sum((a-b)**2 for a,b in zip(q,expected)),1e-28)
            self.assertAlmostEqual(sum(x*x for x in q),1,places=14)
        with self.assertRaisesRegex(ValueError,'zero quaternion'):sandbox.unit_rotation([0,0,0,0])

class ProcessTests(unittest.TestCase):
    def test_dead_processes_do_not_refuse_new_sessions(self):
        from unittest.mock import Mock
        p=Mock();p.pid=123
        # no threads in the snapshot, or gone from it: dead
        for counts in ({123:0},{}):
            with patch.object(sandbox,'thread_counts',return_value=counts),patch.object(sandbox,'process_exited',return_value=False):
                self.assertTrue(sandbox.process_dead(p))
                with patch.object(sandbox,'process_names',return_value=[(123,'vrwebhelper.exe')]),patch.object(sandbox.psutil,'Process',return_value=p):
                    self.assertEqual(sandbox.processes(),[])
        with patch.object(sandbox,'thread_counts',return_value={123:5}),patch.object(sandbox,'process_exited',return_value=True):
            self.assertTrue(sandbox.process_dead(p))
        with patch.object(sandbox,'thread_counts',return_value={123:5}),patch.object(sandbox,'process_exited',return_value=False):
            self.assertFalse(sandbox.process_dead(p))
        # the dead check never asks psutil's per-process system queries (1.4-1.7 s per record() on 2026-12-06)
        p.status.assert_not_called();p.num_threads.assert_not_called();p.num_handles.assert_not_called()

    def test_thread_counts_come_from_one_snapshot(self):
        sandbox._THREADS[0]=0.0
        counts=sandbox.thread_counts()
        import os
        self.assertGreater(counts.get(os.getpid(),0),0)
        self.assertIs(sandbox.thread_counts(),counts)   # reused within max_age

    def test_only_runtime_names_are_queried_for_creation_identity(self):
        with patch.object(sandbox,'process_exited',return_value=False),patch.object(sandbox,'thread_counts',return_value={1:3,2:40,3:20}),patch.object(sandbox,'process_names',return_value=[(1,'unrelated.exe'),(2,'VRChat.exe'),(3,'vrserver.exe')]),patch.object(sandbox.psutil,'Process') as process:
            process.return_value.create_time.return_value=123.5
            self.assertEqual(sandbox.processes(),[{'pid':2,'name':'VRChat.exe','create_time':123.5},{'pid':3,'name':'vrserver.exe','create_time':123.5}])
            self.assertEqual([call.args[0] for call in process.call_args_list],[2,3])

    def test_failed_snapshot_is_an_error_not_a_claim_of_no_vr(self):
        with patch.object(sandbox.kernel,'CreateToolhelp32Snapshot',return_value=sandbox.C.c_void_p(-1).value):
            with self.assertRaises(OSError):sandbox.processes()

class RecoveryTests(unittest.TestCase):
    def test_exiting_owned_helper_warns_and_restores_files(self):
        from unittest.mock import Mock
        with tempfile.TemporaryDirectory() as folder:
            root=Path(folder);target=root/'settings';target.write_bytes(b'original')
            info={'pid':123,'create_time':1,'name':'vrwebhelper.exe'}
            j={'session':'exiting','files':[],'processes':[info],'restored':False}
            p=Mock();p.pid=123;p.create_time.return_value=1
            with patch.multiple(sandbox,ROOT=root,LOCK=root/'lock',JOURNAL=root/'journal'),patch.object(sandbox,'processes',return_value=[info]),patch.object(sandbox,'same_process',return_value=p),patch.object(sandbox.psutil,'wait_procs',return_value=([],[p])),patch.object(sandbox,'process_dead',return_value=False),patch.object(sandbox,'terminate_dead_helper',return_value=True):
                sandbox.backup(j,target);target.write_bytes(b'changed')
                result=sandbox.restore_contents(j)
                self.assertEqual(result['leftover_dead_pids'],[123]);self.assertEqual(target.read_bytes(),b'original')
                self.assertEqual(json.loads(sandbox.JOURNAL.read_text())['dead_processes'],[info])

    def test_stale_watchdog_cannot_stop_a_new_session(self):
        with tempfile.TemporaryDirectory() as folder:
            journal=Path(folder)/'journal';journal.write_text(json.dumps({'session':'new','restored':False}))
            with patch.object(sandbox,'JOURNAL',journal),patch.object(sandbox,'remote') as remote:
                self.assertEqual(sandbox.restore(expected_session='old')['reason'],'session changed')
                remote.assert_not_called()

    def test_watchdog_and_manual_restore_copy_configuration_once(self):
        import time
        with tempfile.TemporaryDirectory() as folder:
            root=Path(folder);target=root/'settings';target.write_bytes(b'original')
            j={'session':'concurrent','files':[],'processes':[],'restored':False}
            with patch.multiple(sandbox,ROOT=root,LOCK=root/'lock',JOURNAL=root/'journal'),patch.object(sandbox,'processes',return_value=[]):
                sandbox.backup(j,target);target.write_bytes(b'changed');sandbox.atomic_json(sandbox.JOURNAL,j)
                entered=threading.Event();release=threading.Event();original=sandbox.fsync_write;calls=[];errors=[];answers=[]
                def copy(destination,data):
                    if str(destination).endswith('.sandbox-restore'):calls.append(destination);entered.set();release.wait(2)
                    return original(destination,data)
                def recover():
                    try:answers.append(sandbox.restore())
                    except Exception as error:errors.append(error)
                with patch.object(sandbox,'fsync_write',side_effect=copy):
                    first=threading.Thread(target=recover);second=threading.Thread(target=recover);first.start();self.assertTrue(entered.wait(2));second.start();time.sleep(.05);release.set();first.join(3);second.join(3)
                self.assertFalse(first.is_alive() or second.is_alive());self.assertFalse(errors);self.assertEqual(len(calls),1);self.assertEqual(len(answers),2);self.assertEqual(target.read_bytes(),b'original')

    def test_refusing_an_existing_vr_session_never_opens_device_ipc(self):
        with patch.object(sandbox,'processes',return_value=[{'pid':1,'name':'VRChat.exe'}]),patch.object(sandbox.mmap,'mmap') as mapping:
            session=sandbox.Session()
            with self.assertRaisesRegex(RuntimeError,'Person is using VR'):session.start()
            mapping.assert_not_called()

    def test_restore_bytes_absence_and_tree_and_idempotence(self):
        with tempfile.TemporaryDirectory() as folder:
            root=Path(folder); original=root/'settings'; original.write_bytes(b'original\r\n\x00')
            absent=root/'absent'; tree=root/'bindings';tree.mkdir();(tree/'a').write_bytes(b'binding')
            j={'session':'test','files':[],'processes':[],'restored':False}
            with patch.multiple(sandbox,ROOT=root,LOCK=root/'lock',JOURNAL=root/'journal'),patch.object(sandbox,'processes',return_value=[]):
                for p,t in [(original,False),(absent,False),(tree,True)]:sandbox.backup(j,p,t)
                sandbox.atomic_json(sandbox.JOURNAL,j);sandbox.LOCK.write_text(json.dumps({'session':'test'}))
                original.write_text('changed');absent.write_text('new');(tree/'extra').write_text('new')
                self.assertTrue(sandbox.restore()['restored'])
                self.assertEqual(original.read_bytes(),b'original\r\n\x00');self.assertFalse(absent.exists())
                self.assertEqual(list(p.name for p in tree.iterdir()),['a']);self.assertFalse(sandbox.LOCK.exists())
                self.assertTrue(sandbox.restore()['already_restored'])

    def test_foreign_process_prevents_writes_and_keeps_recovery(self):
        with tempfile.TemporaryDirectory() as folder:
            root=Path(folder);journal=root/'journal';journal.write_text(json.dumps({'session':'x','files':[],'processes':[],'restored':False}))
            with patch.multiple(sandbox,JOURNAL=journal),patch.object(sandbox,'processes',return_value=[{'pid':123,'create_time':1,'name':'VRChat.exe'},{'pid':124,'create_time':1,'name':'vrserver.exe'}]):
                # A foreign SteamVR (with or without a VRChat in it) refuses; a desktop VRChat alone does not (test_orphan, SBX-1).
                with self.assertRaisesRegex(RuntimeError,'unowned VR processes'):sandbox.restore()
                self.assertFalse(json.loads(journal.read_text())['restored'])

class InputTests(unittest.TestCase):
    def test_camera_modes_reject_unknown_values_before_sending_osc(self):
        s=self.session()
        with patch.object(sandbox.socket,'socket') as socket:
            for mode in [-1,7,True,1.5]:
                with self.assertRaisesRegex(ValueError,'mode'):s.call({'action':'camera_mode','mode':mode})
            socket.assert_not_called()

    def session(self):
        s=object.__new__(sandbox.Session)
        s.shared=sandbox.Shared();s.guard=threading.Lock();s.stop=threading.Event();s.mutex=123;s.j={}
        return s

    def test_trigger_press_releases_analog_click_and_touch(self):
        s=self.session();observed=[]
        with patch.object(sandbox.kernel,'WaitForSingleObject',return_value=0),patch.object(sandbox.kernel,'ReleaseMutex'),patch.object(s.stop,'wait',side_effect=lambda _:observed.append(list(s.shared.devices[2].inputs))):
            s.call({'action':'input','device':'right','input':'trigger','value':1,'duration_s':.12})
        self.assertEqual([observed[0][i] for i in [0,4,19]],[1,1,1])
        self.assertEqual([s.shared.devices[2].inputs[i] for i in [0,4,19]],[0,0,0])

    def test_bad_duration_does_not_leave_any_input_down(self):
        s=self.session()
        with self.assertRaisesRegex(ValueError,'duration'):
            s.call({'action':'input','device':'right','input':'trigger','value':1,'duration_s':99})
        self.assertEqual(list(s.shared.devices[2].inputs),[0]*20)

    def test_flick_changes_both_axes_together_and_returns_to_center(self):
        s=self.session();observed=[]
        with patch.object(sandbox.kernel,'WaitForSingleObject',return_value=0),patch.object(sandbox.kernel,'ReleaseMutex'),patch.object(s.stop,'wait',side_effect=lambda _:observed.append(list(s.shared.devices[2].inputs)[2:4])):
            s.call({'action':'flick','device':'right','stick':[-.8,.5]})
        self.assertAlmostEqual(observed[0][0],-.8);self.assertEqual(observed[0][1],.5)
        self.assertEqual(observed[1],[0,0])

if __name__=='__main__':unittest.main()


class BridgeSessionsBeside(unittest.TestCase):
    """A desktop VRChat of Orbiters' bridge in a profile of its own (2026-11-15) coexists with the shared session."""

    def cmdline(self, args):
        from unittest.mock import Mock
        process = Mock()
        process.cmdline.return_value = args
        return patch.object(sandbox.vrchat_life.psutil, 'Process', return_value=process)

    def test_a_bridge_session_is_told_apart_by_its_own_profile_and_osc(self):
        bridge = ['C:/VRChat/VRChat.exe', '--no-vr', '--profile=1', '--osc=9010:127.0.0.1:9011', '-screen-fullscreen', '0']
        with self.cmdline(bridge):
            self.assertTrue(sandbox.vrchat_life.bridge_session(1))
        for other in (['C:/VRChat/VRChat.exe', 'vrchat://launch?id=x', '-screen-fullscreen', '0'],          # the sandbox's or the owner's VR
                      ['C:/VRChat/VRChat.exe', '--no-vr', '--profile=0', '--osc=9010:127.0.0.1:9011'],    # the owner's own profile
                      ['C:/VRChat/VRChat.exe', '--no-vr', '--profile=2'],                                 # no ports of its own
                      ['C:/VRChat/VRChat.exe', '--profile=1', '--osc=9010:127.0.0.1:9011']):              # in VR
            with self.cmdline(other):
                self.assertFalse(sandbox.vrchat_life.bridge_session(1), other)

    def test_a_bridge_session_neither_refuses_the_sandbox_nor_is_recorded_as_its_own(self):
        with patch.object(sandbox, 'process_exited', return_value=False), \
                patch.object(sandbox, 'thread_counts', return_value={2: 30, 3: 20}), \
                patch.object(sandbox, 'process_names', return_value=[(2, 'VRChat.exe'), (3, 'vrserver.exe')]), \
                patch.object(sandbox.vrchat_life, 'bridge_session', side_effect=lambda pid, *_: pid == 2), \
                patch.object(sandbox.psutil, 'Process') as process:
            process.return_value.create_time.return_value = 1.0
            self.assertEqual([p['pid'] for p in sandbox.processes()], [3])

    def test_a_launch_beside_a_bridge_session_waits_for_nothing_but_a_launcher(self):
        running = {'state': 'RUNNING'}
        beside = [{'name': 'VRChat.exe', 'pid': 2}]
        eac = {'name': 'EasyAntiCheat_EOS.exe', 'pid': 9}
        snap = lambda procs: {'services': {'EasyAntiCheat_EOS': running, 'EasyAntiCheat_EOSSys': running}, 'processes': procs, 'beside': beside}
        self.assertTrue(sandbox.vrchat_life.idle(snap([eac])))
        self.assertFalse(sandbox.vrchat_life.idle(snap([eac, {'name': 'start_protected_game.exe', 'pid': 7}])), 'a launch under way')
        self.assertFalse(sandbox.vrchat_life.idle(snap([eac, {'name': 'VRChat.exe', 'pid': 8}])), 'the sandbox\'s own VRChat still runs')
        stopped = {'services': {'EasyAntiCheat_EOS': {'state': 'STOPPED'}, 'EasyAntiCheat_EOSSys': {'state': 'RUNNING'}}, 'processes': [], 'beside': []}
        self.assertFalse(sandbox.vrchat_life.idle(stopped), 'alone, the 2026-11-13 rule stands')

    def launched_with(self, profile):
        """The command line `Session.launch` gives launch.exe, with EAC idle and VRChat up at once."""
        from unittest import mock
        s = sandbox.Session()
        s.j = {'processes': []}
        with patch.object(sandbox.vrchat_life, 'wait_idle', return_value=0),              mock.patch.object(sandbox.vrchat_life, 'Sampler'),              mock.patch.object(sandbox, 'atomic_json'),              mock.patch.object(sandbox.subprocess, 'Popen') as popen,              mock.patch.object(sandbox.Session, 'record'),              mock.patch.object(sandbox.Session, 'vrchat', return_value={'pid': 5, 'create_time': 2e9}):
            s.launch('vrchat://launch?ref=orbiters.cc&id=x', profile)
        return popen.call_args[0][0][1:], s

    def test_the_vr_launch_names_the_default_profile(self):
        args, s = self.launched_with(0)
        self.assertEqual(args[:2], ['vrchat://launch?ref=orbiters.cc&id=x', '--profile=0'])
        self.assertFalse(any(a.startswith('--osc') for a in args), "the owner's VRChat keeps VRChat's own OSC ports")
        self.assertNotIn('--no-vr', args)
        self.assertEqual(s.osc_in(), 9000)

    def test_a_bridge_sessions_vr_launch_has_its_profile_and_its_osc_ports(self):
        args, s = self.launched_with(1)
        self.assertIn('--profile=1', args)
        self.assertIn('--osc=9010:127.0.0.1:9011', args, 'the ports the bridge gives profile 1 (sessions.rs)')
        self.assertNotIn('--no-vr', args, 'VR mode: controllers, not the keyboard and mouse')
        self.assertEqual(s.osc_in(), 9010, 'neutral and camera_mode talk to that VRChat')
        self.assertFalse(sandbox.vrchat_life.bridge_session(0, type('P', (), {'cmdline': lambda self: ['VRChat.exe', *args]})()),
                         'a VR VRChat of the sandbox is never taken for a desktop bridge session')

    def test_keep_app_leaves_the_installed_app_running(self):
        source = Path(sandbox.__file__).read_text(encoding='utf-8')
        self.assertIn("if not keep_app:self.stop_installed_app()", source)
        self.assertIn("'--keep-app'", source)


class PointingTheLaser(unittest.TestCase):
    """`point`: the controller is placed so that VRChat's laser (laser_deg below its -Z) goes through the picked pixel."""
    def view(self, yaw_deg=0.0):
        import math
        c, s = math.cos(math.radians(yaw_deg)), math.sin(math.radians(yaw_deg))
        head = [c, 0, s, 0.2, 0, 1, 0, 1.65, -s, 0, c, -0.1]
        eye = [1, 0, 0, -0.032, 0, 1, 0, 0, 0, 0, 1, 0.015]
        return {'head': head, 'eyes': [{'eye_to_head': eye, 'projection': [-1.0, 1.0, -1.2, 1.2]}]}

    def laser(self, view, pixel, laser_deg=64.5):
        import geometry, math
        position, q = geometry.pointing_pose(view, pixel, [1000, 1000], {'origin': [0, 0, 0], 'rotate_xyz': [-laser_deg, 0, 0]})
        a = math.radians(laser_deg)
        return position, geometry.rotate(q, [0, -math.sin(a), -math.cos(a)])

    def test_the_laser_goes_through_the_picked_pixel(self):
        import math
        for yaw in (0.0, 35.0, -120.0):
            v = self.view(yaw)
            for pixel, ray in (([500, 500], [0, 0, -1]), ([750, 250], [0.5, 0.6, -1]), ([100, 900], [-0.8, -0.96, -1])):
                _, laser = self.laser(v, pixel)
                c, s = math.cos(math.radians(yaw)), math.sin(math.radians(yaw))
                world = [c * ray[0] + s * ray[2], ray[1], -s * ray[0] + c * ray[2]]
                n = math.sqrt(sum(x * x for x in world))
                for got, want in zip(laser, [x / n for x in world]):
                    self.assertAlmostEqual(got, want, places=6, msg=(yaw, pixel))

    def test_the_controller_sits_just_in_front_of_the_eye(self):
        position, _ = self.laser(self.view(0.0), [500, 500])
        self.assertAlmostEqual(position[0], 0.2 - 0.032, places=6)
        self.assertAlmostEqual(position[1], 1.65, places=6)
        self.assertAlmostEqual(position[2], -0.1 + 0.015 - 0.05, places=6)


class TestBase(unittest.TestCase):
    """No test reaches the owner's machine: every path sandbox.py changes lives under the temp test base."""
    def test_every_machine_path_is_inside_the_test_base(self):
        base = Path(sandbox_testbase.BASE).resolve()
        for path in (sandbox.ROOT, sandbox.LOCK, sandbox.JOURNAL, sandbox.STEAM, sandbox.PATHS, sandbox.SETTINGS, sandbox.HOME,
                     sandbox.LOCAL, sandbox.ROAMING):
            self.assertTrue(Path(path).resolve().is_relative_to(base), path)

    def test_a_test_base_outside_the_temp_directory_is_refused(self):
        import os
        with patch.dict(os.environ, {'ORBITERS_VR_SANDBOX_TEST_BASE': str(Path(sandbox.__file__).parent)}):
            with self.assertRaises(SystemExit):sandbox.machine_base()
