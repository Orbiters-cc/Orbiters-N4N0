# A sandbox turn today (2026-12-19), with the recovered harness

Shorthand used below (Git Bash):

```
H=C:/Users/Enzo/.orbiters-build/night-1119/batch-1227/harness
SB=C:/Users/Enzo/.orbiters-build/night-1119/batch-1227/wt-harness/bridge/vr-sandbox   # a checkout of b1227/harness (since 2026-12-22): preflight uses the controller beside it
PF=$SB/sandbox-preflight                # preflight, wear, respawn, board_view, turncheck; export HARNESS_DATA=$H/sandbox-preflight (reference views, turns.log)
VS=C:/Users/Enzo/.orbiters-build/vr-sandbox   # sandbox ROOT: the test app must sit under it
Q=C:/Users/Enzo/.orbiters-build/sota/bench/deskcargo.sh   # the build queue
LEDGER=C:/Users/Enzo/.orbiters-build/night-1119/batch-1218/SANDBOX-TURNS.md
```

Rules for every turn:
- The orchestrator grants the turn, and the owner is away.
- You never launch VRChat or SteamVR yourself: `preflight pre --acquire` does it, within the budget.
- You never taskkill VRChat, never answer a firewall prompt, and never touch the owner's app, SteamVR settings, VRChat profile 0 or Documents.
- At most 30 minutes, and at most one launch per turn.

## 0. Before asking (read-only, nothing acquired)

```
python $PF/turncheck.py --launches 1 --exe "$VS/b1227-camera-held/orbiters-desktop.exe" --avatar "SDK: M3 edge marks"
```

Go on only if it prints `READY to ask for a turn`. It refuses when any of these hold:
- someone holds the sandbox, or a VR process runs without a session;
- the EAC driver is marked for deletion;
- the boot budget (20) or the day budget (8, with 2 kept in reserve) is used up;
- the probes, the driver manifest, the avatar's `.vrca` or the exe is missing;
- the restorer differs from `$SB/sandbox.py`.

It also prints the steamvr.vrsettings sha256. Then:

```
T=$H/turns/$(date +%m%d-%H%M)-<stream>; mkdir -p $T
cp "C:/Program Files (x86)/Steam/config/steamvr.vrsettings" $T/steamvr.vrsettings.before   # read-only copy
tasklist | grep -i -E "orbiters|vrchat|vrserver|vrmonitor" > $T/procs.before
echo "<stream> $(date -u +%FT%H:%M) START turn granted by orchestrator" >> $LEDGER
```

## Rule (2026-12-20): the calibration check is turned on while the app runs, and proven before VRChat launches

Since 0.3.17-nightly.9 the app clears `calibration_check` at every start (`calcheck::not_carried_over`, `service.rs`): writing it into
the stand-in's settings.json before a start does nothing (the 2026-12-20 06:00Z turn spent launch 6 of 8 on five runs that never
recorded). Turn it on after the start with `camera-held/calswitch.py on --exe <staged app> --logs <its logs>`: it reads the service's
port and token from that test app's own overlay command line and sends the settings patch the headset's Settings row sends (proven
offline by the desktop test `the_calibration_check_is_cleared_at_a_start_and_turned_on_by_a_patch_over_the_link`; `calswitch.py
self-test`). `held_film.py` does this at every start.

Every turn that needs the recorder runs the dry run first (`held-film/turn.sh`): `sandbox.py acquire` (SteamVR's session only, no
EAC launch), then for each staged app: start it, `calswitch.py on`, wait for its "calibration check: recording" line, stop it. Any app
that does not record ends the turn there (post, approved shutdown), before `preflight.py pre` launches VRChat.


## Rule (2026-12-21): the headset stays worn, every run starts with the camera opened fresh, the film is scored on its own

- **Head-still motions.** SteamVR ends the emulated headset's interaction about 10 s after its pose last changed enough, and the app
  pauses ("headset worn=false": nothing placed, every look "unplaced", why=2) while its tools stay drawn where they were. A 1 mm sway
  was not enough (launch 2 of 2026-12-21: every run paused from 4 s into the stick turn to the end). `held_turn.play` now sways the
  head 1 cm across and 2 deg of pitch at 0.5 Hz, from the film's lead on (`sway_until`). The dry run proves it before VRChat:
  `held_film.py awake-check` holds the head with the sway alone for 25 s with the first app running and fails the turn on any
  "headset worn=false".
- **Same start for every run.** An app started while VRChat's camera is already in the right hand may read it as opened by the left
  hand and never take it (main's fast run). `held_film.py` now waits `--settle-s` (20 s) after each start, closes VRChat's camera,
  opens it in view with the right hand and takes it with the right grip (each read back in the app's log), and only then starts
  the recorder.
- **Film-true score.** `camera-held/film_offsets.py table --turn <turn>`: per frame, where our four fiducials put N4N0's five marks
  against where the film shows them (mrad, film grain 2.8 mrad a pixel), frames with the tools off the panel counted apart. It needs
  no look record and still reads frames while the app is paused. The guide card under or beside the panel is ours (the calibration
  check's card), not VRChat's.

## Rule (2026-12-21, later): the awake check reads SteamVR; the owner's frame rates and his "turning around it"

- **Awake check.** The app logs "headset worn" only on a change, so a quiet log proves nothing. `awake-check` reads SteamVR's own
  activity level (`activity.py`, a Background client; levels 1 and 2 count as worn, as in the app) and the app's lines. The sway
  must keep both in use for 25 s, and a still head must go off (SteamVR's Idle, ~10 s: the control). A larger sway is tried before
  failing, and the turn plays with the size that passed (`--sway-scale`).
- **Frame rate.** The sandbox VRChat ran at 53-68 fps (recorder, 1221-0449); the owner sees 17-38. `fpshold.py run` holds it near
  a run's `@fps` (`--run label:half@20=exe`) with gpu-lab's load beside it (`harness/gpu-load`, `--work-file`), read from SteamVR's
  compositor timings of VRChat. `vrchat_rate.py --turn` proves the rate per motion from the app's own recorder. The dry run
  proves the timings readable (`fpshold.py probe`).
- **Motions.** `make_around.py` writes `turns/kf-around` (alias.json names the slots): walking around the held camera (half,
  full), the body turning with it at 1.2 m (half, full, 0.94 m/s), a full stick circle with the hand moving, stick-turn, sideways.
- **No pose delay.** The emulated driver sends poses with no velocity and no time offset, and the film is the compositor's eye:
  a wireless link's late warp in the headset is not visible here.

## (a) Held camera: `b1227/camera-held`

1. **Build (queue, release lane, the bin alone).** Never add `--example`: that turns on test-support, so there is no overlay and preflight reports NOT READY.
   ```
   bash $Q C:/Users/Enzo/.orbiters-build/night-1119/batch-1227/wt-camera-held build --release -p orbiters-desktop --bin orbiters-desktop
   mkdir -p $VS/b1227-camera-held && cp <target-desktop>/release/orbiters-desktop.exe $VS/b1227-camera-held/
   cp $VS/onnxruntime*.dll $VS/openvr_api.dll $VS/b1227-camera-held/   # these DLLs are copied from the sandbox root, never from the owner's install
   ```
   The worktree must have main merged in, because stream A's recorder (`calcheck`) is on main at b14573433. Check with `git -C <wt> merge-base --is-ancestor b14573433 HEAD`.
2. **Keyframes (queue, offline):**
   ```
   CALCHECK_EXPORT=$T/kf bash $Q <main worktree> test -p orbiters-desktop --bin orbiters-desktop calcheck::motions::tests::export_keyframes -- --ignored --exact
   for f in $T/kf/*.json; do python tools/calcheck/play_motion.py $f --dry-run || break; done
   ```
3. **Take the turn.** Run it in the background with a timeout of at least 900 s, and wait for `^READY`:
   ```
   python $PF/preflight.py pre --owner b1227/camera-held --acquire --wait 1800 \
     --exe "$VS/b1227-camera-held/orbiters-desktop.exe" --avatar "SDK: M3 edge marks" --camera --held right > $T/pre.log 2>&1
   ```
   `pre` does the following:
   - it seeds the stand-in account (never `accounts/*/vrchat-session.bin`);
   - it launches VRChat on profile 1 in a private instance of the test user, which uses one launch;
   - it wears the avatar from Avatars > SDK Test Avatars;
   - it starts the app with the test switches;
   - it opens the camera into the right hand, checked by `camera reckon: opened`.

   On NOT READY, `pre` releases the turn itself. Then write the ledger line and stop.
4. **Turn on the recorder (UNPROVEN step).** Set `"calibration_check": true` in the stand-in's settings:
   ```
   python -c "import sys,json;sys.path.insert(0,r'$PF');import standin_paths as s;f=s.settings_file('b1227/camera-held');d=json.loads(f.read_text('utf-8'));d['calibration_check']=True;f.write_text(json.dumps(d,indent=2),'utf-8')"
   python $SB/sandbox.py call --owner b1227/camera-held '{"action":"app_stop"}'
   python $SB/sandbox.py call --owner b1227/camera-held '{"action":"app","app_exe":"<exe>","logs":"<exe folder>/logs"}'
   ```
   Then confirm two things:
   - `panels: may show` appears again in `<logs>/n4n0.log`;
   - the guide card shows.

   If it does not, the setting is not read from there: go to post. `standin_paths.check()` refuses any path in the owner's real folders.
5. **Play the motions on the guide's schedule.** The guide gives 8 s ready, then 7 motions, slow and fast, 8 s each.
   ```
   export CALCHECK_OWNER=b1227/camera-held
   for m in <the 14 files in the guide's order>; do python tools/calcheck/play_motion.py $T/kf/$m --harness $H/calcheck-client; done
   ```
   `calcheck-client/client.py` refuses unless `CALCHECK_OWNER` holds the turn now.

   During any wait longer than 5 minutes, renew the lease with `{"action":"overlays"}`. An idle turn lapses at 10 minutes.
6. **Collect, then leave clean:**
   ```
   cp <exe folder>/logs/calibration/*.jsonl <exe folder>/logs/n4n0.log <exe folder>/logs/vr-test.log $T/
   python $PF/preflight.py post --owner b1227/camera-held --note "camera-held calcheck, 14 motions"
   python $SB/sandbox.py shutdown --owner b1227/camera-held --approved "orchestrator turn <time>: end of turn"
   ```
7. **After the turn.** Check three things:
   - `cmp` steamvr.vrsettings against `$T/steamvr.vrsettings.before`;
   - no vrserver, vrmonitor or VRChat is left;
   - the installed app's state is as in `procs.before`. It was not running at 03:28, so it stays not running; never start it here.

   Then write the ledger line `FINISHED` and score offline:
   `CALCHECK_FILE=$T/<n>.jsonl bash $Q <main wt> test -p orbiters-desktop --bin orbiters-desktop calcheck::score::tests::score_file -- --ignored --exact --nocapture`.
   Label every figure "sandbox: wiring check, not headset lag". The sandbox has no controller velocity, and the poses are eased.

What can go wrong in (a), and how the turn aborts:
- **NOT READY at pre** (launch failure, EAC 30005, wrong world, avatar not worn, camera not opened): `pre` releases the turn itself. Write the ledger line, and do not retry with another launch in the same hour.
- **The app is not isolated, or it would get the real home:** `step_app` refuses before READY (preflight 511-528).
- **The recorder does not start after step 4:** go straight to post. Nothing is retried.
- **The headset reports "taken off"** after 20 s without input: the pose calls keep it on. The motions run back to back, with no pause over 15 s.
- **vrserver crashes, or a firewall dim covers the screen:** stop playing, run `post` and then `shutdown --approved`, and report. Never click the prompt.
- **30 minutes reached, or the owner comes back** (turncheck's idle warning, or the lease lapses): same abort, `post` then `shutdown --approved`.
- **The restore check fails after shutdown** (vrsettings differ): do not repair by hand. Report the two hashes. sandbox.py restores from its hash-checked backups (sandbox.py 664-683, 870-931).

## (b) Translation turn (After The Rain, the sign board)

The test app comes from `b1227/translate-turns`, built and staged as in (a)1 into `$VS/b1227-translate/`. The onnxruntime DLLs are required: without them the app says "The text reader could not start".

The first turn of this harness must rebuild the lost references:
- `state/spawn-view.jpg`: written by respawn.py after a respawn whose view changed (respawn.py 295-308);
- `state/board-view.jpg`: board_view would copy a seed from batch-1206, which is gone;
- `state/board-mid.jpg`: optional.

1. `python $PF/turncheck.py --launches 1 --exe "$VS/b1227-translate/orbiters-desktop.exe" --avatar "SDK: M3 edge marks"`, then the steps from section 0.
2. `python $PF/preflight.py pre --owner b1227/translate-turns --acquire --wait 1800 --exe "$VS/b1227-translate/orbiters-desktop.exe" --avatar "SDK: M3 edge marks" --respawn > $T/pre.log 2>&1`
   Wait for `^READY`. On the first turn, the respawn makes `state/spawn-view.jpg`.
3. **First turn only, to re-take the board reference:**
   ```
   cd $PF && python -c "import board_view as b,shutil;b.route('b1227/translate-turns');s,k=b.view('b1227/translate-turns',0.0,'seed');print(k)"
   ```
   - Look at the printed picture. The words box ("Pens" .. "Ambience") must be whole and centred.
   - Only if it is, copy it to `state/board-view.jpg`.
   - If it is not, run `respawn` (`python $PF/preflight.py respawn --owner b1227/translate-turns --avatar "SDK: M3 edge marks"`) and try once more.
   - Later turns: `python $PF/board_view.py --owner b1227/translate-turns --avatar "SDK: M3 edge marks"` (READY means the gate passed).
4. **Translate and move.** Use the stream's own driver:
   - press the Translate tile (`ORBITERS_DEV_INPUT` press line, or the laser);
   - give smooth stick turns of ±90° (`{"action":"input","device":"right","input":"stick_x","value":0.9,"duration_s":...}`);
   - orbit the head around the sign (`pose` on head), and walk past the sign.

   After each motion, take a picture: `p.capture_small` / `board_view.view`.

   Keep `<logs>/translate.log` and the pictures in `$T`.
5. Collect, then post, shutdown and the checks after the turn, as in (a)6-7.

What can go wrong in (b), and how the turn aborts:
- **The board reference cannot be re-taken** (the route lands elsewhere twice): post. The turn counts as reference-only, and the next turn starts from the board by hand.
- **`board_view` NOT READY** (scale or yaw out of the gate): `respawn` once, then post.
- **The text reader does not start** (missing DLL): post, fix the staging offline, and ask for a new turn.
- **Any other problem:** the same aborts as in (a).

Unit fixtures that are gone (`regress/`) do not block a turn. They only make `test_dry.py` and `test_respawn_row.py` fail offline until new pictures are kept.

### 2026-12-21: reading VRChat's rate from SteamVR's frame timings (corrected after launch 5)
- SteamVR keeps ONE timing record per VRChat frame; `m_nNumFramePresents` is the number of vsyncs that frame was shown on.
- VRChat's fps = records a second. The compositor's rate = the sum of presents a second. Records presented once are not
  the frame rate: when every frame is shown 2+ times that count is 0 although VRChat runs steadily.
- Read this way, launch 4's VRChat ran 37-65 fps (never held at 20/35) under a 65-77 Hz compositor; launch 5's
  "compositor 19-21 Hz" was VRChat itself at ~20 fps.
- Launch 6 (render target 3405x3715 + GPU load, corrected metric): VRChat held 18.9-20.8 fps, GPU 38-44 ms a frame, but
  every frame was presented exactly twice: compositor 38-41 Hz, not 72. With this driver a GPU-bound VRChat (by render
  target or load) still drags the compositor to about twice VRChat's rate. The owner's case (17-38 fps under 72 Hz) is
  not reproduced by GPU means in the sandbox.
- vrchat_rate.py, fpshold.py and activity.py use the corrected metric (self-tests pass).
- The driver reads render-target.txt once at SteamVR start and caps it at 4096 a side; camera-solve/turn-gpubound.sh
  swaps in an 8192-cap build and restores both files with hashes. 3405x3715 (2.6x) fits the stock cap.
- Slowing VRChat on the CPU (affinity mask, cpuhold.py) is unproven: its dry run on a stand-in failed on a busy machine,
  and VRChat's anti-cheat may refuse affinity changes.
