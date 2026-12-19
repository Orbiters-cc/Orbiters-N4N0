# Sandbox preflight (batch 1207)

Tested live 2026-12-06 in two turns of `b1207/sandbox-preflight` with nightly.10: turn 2 READY in 125 s (VRChat, menus,
M3, app, camera opened on the 2nd gesture and held left, film); see `runs/test*.log` and `turns.log`. Not exercised live:
a cold restart, a build with the `panels:` line (9be93ce4). After the reboot (test4k, ONE launch): 3 of 5 starts READY,
M3 worn by the menu path from M2 (VRChat log 19:29:10 local); run 1 failed on the stand-in account's openvr path (fixed),
run 3 on the main menu's double tap (shorter gaps since, not yet proven). Not yet live: the 20:xx isolation fixes.

One script every VR sandbox holder runs **first thing in its turn**, and once more at the end. It brings the shared
sandbox to a known state and prints `READY` with facts, or `NOT READY: <reason>` within ~3 minutes and releases the turn
at once, so nobody loses a turn to the harness traps of 2026-12-06.

```
P=C:/Users/Enzo/.orbiters-build/night-1119/batch-1207/sandbox-preflight/preflight.py
python $P pre  --owner <your stream> --exe C:/Users/Enzo/.orbiters-build/vr-sandbox/<your folder>/orbiters-desktop.exe --acquire [--camera [--held left|right]]
...your scripted session (same --owner)...
python $P post --owner <your stream> --note "what the turn did"
python $P facts        # read only, any time: holder, queue, VRChat, world, avatar, EAC, film budget, last turns
```

Exit code: 0 READY, 1 NOT READY. Pass `--acquire` to wait for a ticket inside `pre` (the 3-minute budget starts at the
grant), or take the turn yourself first (`sandbox.py acquire --owner <stream>`) and leave it out.

## What `pre` does, in order

1. **Turn**: you hold it (or `--acquire` waits for it).
2. **VRChat**: the session's VRChat is profile 1 (test account), on VRChat's own OSC ports (OSCQuery says 9000; a
   `--osc=9010` launch shows no panels at all), in a private instance of the test account in After The Rain (`--world`),
   entered (VRChat's own log). No VRChat: one launch (`osc_default`). Wrong profile/ports/world: one cold restart and a
   launch. Before any launch EAC's `DeleteFlag` is checked (NOT READY if marked for deletion). `--no-launch` forbids launches.
3. **Neutral**: an app still running in your turn is stopped; then the sandbox's `neutral` action: inputs released, head and
   hands at the start poses, VRChat's camera off (OSC Mode 0), main menu closed (VRChat log). Then the preflight LOOKS itself
   (head 35 deg down, `wear.menu_seen`) and presses once per menu still seen, up to twice; still open: NOT READY. Reason: the
   sandbox's own Quick Menu check counts navy pixels low in the view, and on the navy floor where the avatar stood on 12-06
   it reads 1.00 with no menu and 0.49 with the Quick Menu, so its "was open, closed" OPENED it (the 'QM left open' traps).
4. **Avatar** (`--avatar`, REQUIRED, no default: e.g. `--avatar "SDK: M3 edge marks"`). Worn only when VRChat's own log (`output_log_*.txt` of this
   launch) says `Switching <account> to avatar SDK: <name>` as its LAST switch, AND a parameter only that avatar has is live in
   OSCQuery's tree (M3: `N4N0/Capture/Marks`; M2: `N4N0/World`; see `wear.py UNIQUE`). OSCQuery's `/avatar/change` is never
   read and OSC `/avatar/change` is never sent: **it does not wear a Build & Test avatar**, OSCQuery only echoes the value sent
   (this preflight's earlier "tested 12-06 12:20: M2 -> M3 in 1 s" was wrong: VRChat's log has no such switch, every OSC wear
   that day logged `avatars/local:sdk_M3edgemarks 404 Avatar Not Found`, and OSCQuery only echoed the value sent;
   translate-vr-anchor lost two turns to it, 13:49 and 14:14). The OSC path is gone from the code.
   **Works live since 19:29 local (test4k run 4, M2 -> M3).** What made it work: the laser from (0, 1.45, -0.05) at 45 deg,
   its end followed along the beam's line (the beam splits on the SDK rows), aim OPEN loop (the end reads ~40 px above the
   real hit; the old closed loop corrected off target), the name above Apply read fuzzily (OCR gives 'arks', 'ma ks'),
   Apply pressed 30 px BELOW its label (on the label nothing happens), the double tap with 60-120 ms gaps.
   Already worn (the common case): nothing is pressed. Not worn: the menu path (`wear.py`, v2 of 15:30), head yaw 10 pitch
   -35, hands at the start poses:
   - **Never assumes a menu's state.** A picture before any press and after each one says `main menu`, `Quick Menu` or
     `nothing` (`wear.menu_seen`: the menu's neutral-dark panel; regression set `regress/` + `labels.json`, 16 pictures).
     Order: look, one tap, one tap, double tap. Quick Menu seen: its Avatars tile (OCR, or placed from its grid neighbour
     "Groups") opens the main menu's Avatars page. **No menu seen open within 25 s: NOT READY at once, no retry.**
   - Every target is placed relative to the main menu's panel outline found in the picture, read by Windows OCR on the native
     picture, and when that read is thin once more with the head 0.22 m closer (mapped back by feature matching):
     "SDK Test Avatars" (else the Avatars tab first), the tile whose label reads `M3 edge marks` (scrolling; a tile is never
     clicked unread), the selected name read above Apply, Apply (never pressed unread).
   - Each click: the right laser pointed once (open loop, depths 1.0/0.8/1.3/0.6 m); its end is logged, not chased.
   - Then VRChat's log must say exactly `Switching … to avatar SDK: M3 edge marks` (any other name: NOT READY naming it, one
     retry), and the parameter is waited for up to 10 s. Bounded by the preflight's own deadline.
   Pictures: `shots/<owner>/wear-*.jpg`. Every VRChat launch starts on the account's default avatar ("Orbiters").
   Offline checks: `python test_preflight.py`, `python test_dry.py` (the whole wear against a fake sandbox serving `regress/`).
5. **App**: `--exe` (must be under `C:\Users\Enzo\.orbiters-build\vr-sandbox\`) started by the sandbox's `app` action, logs in
   `--logs` (default `<exe folder>\logs`), on its **stand-in account** `vr-sandbox\accounts\<owner>` (see "Isolation"): an
   app resolving a folder to the owner's, with settings pointing outside, or with a linked openvr folder is NOT READY. Waits for `panels: may show` in the new part of `vr-test.log` (rotation to
   `vr-test.old.log` handled); restarts the app once (the app started while VRChat loaded never ran its panels).
6. **Camera** (`--camera`): 25 s after the app's start (`--camera-settle`), camera closed, head 35 deg down, left hand at
   (-0.25, 1.2, -0.35), the `camera` gesture; the log must say `camera reckon: opened` within 6 s. Else a picture
   (`camera-fail-N.jpg`), ONE short left menu press, and again (3 tries). On 12-06 the FIRST gesture of a turn left VRChat's
   Quick Menu open instead of the camera 3 times out of 3 (camera-patterns-2's run too; cause not found), and the right stick's
   flicks then turned the avatar; the toggle and second gesture opened it every time. The panel pose in
   that line must be within `--view-deg` (40) of the head's view and 0.1-1.2 m away. `--held left|right`: that grip, and the
   log must say `taken: Some(0|1)`. Picture: `shots/<owner>/camera-open.jpg`.
7. **Film self-test**: `film-probe.exe` (this folder's `film_probe.cpp`, built into the sandbox root) records 30 left-eye
   frames at half size over 2 s as JPEG. Also prints the frame budget of the sandbox's own `motion-probe.exe` at the
   session's render size (2 GiB of native frames, both eyes: 55 at 2112x2304, 24 at 3168x3456).

On READY the head and hands are at the start poses (head 35 deg down with `--camera`), the app runs, VRChat's camera is
open (and held) if asked. State: `state/<owner>.json`. Without `--keep-on-fail`, NOT READY releases the turn and writes
`turns.log`.

8. **Real untouched**: the owner's watched files, registry values and SteamVR settings (see "Isolation") against their
   state when the app started; any change: app stopped, NOT READY naming it. Repair nothing: tell the orchestrator.

## Respawn (`pre --respawn`, or `respawn` in your held turn)

```
python $P respawn --owner <your stream> --avatar "SDK: M3 edge marks" [--acquire]
python $P pre ... --respawn          # after the avatar step, before the app
```

The avatar is put back at After The Rain's spawn through VRChat's Quick Menu. This never launches, cold-starts or closes
VRChat, and the turn is kept either way. It takes ~45 s, plus a neutral pass.

1. With the head pitched down, the left menu button is pressed until the picture shows the Quick Menu.
2. The menu's bottom row (Home / Respawn / Calibrate / Safety) is found by its own words, anywhere in the view and
   whatever page is above it (`find_row`). The OCR reads overlapping tiles in one PowerShell, about 11 s. "Respawn"
   needs a row neighbour on its line, so the board's "Respawn Pickups" doesn't count. If the row isn't seen, the head
   looks up/down 12° and left/right 15°; the menu stays, held by the left hand.
3. The right laser presses at a depth from the row's size: 0.52 m on the measured layout (Home 102 px left of
   Respawn), farther when the menu is seen smaller (near17's layout: 75 px, 0.71 m). The beam end reading is only
   logged, since it misreads over the zebra rug.
4. A confirm dialog, if one appears, is answered, and the menus are closed.
5. Proof: the level view at the start poses must match `state/spawn-view.jpg`. Matching means an ORB feature shift of
   at most 4 px with at least 80 matches; the run gives 0.0 px over ~1500.
6. The fact line also says where the avatar started ("already at spawn" / "away from spawn").

It ends NOT READY, with the pictures (`shots/<owner>/respawn-HHMMSS/`), when the view does not match.

**Proven live, as coded (kept separate from offline scores):**
- The current code (row finder, depth from Home's distance, the 15 px depth nudge) was proven 2026-12-07 04:09–04:20Z
  in `test_near17_start.py` (runs/near17start.log). Respawn was 3/3 from the board's spot, with a release app started
  and stopped between runs; two of the three had the beam unreadable over the rug (372 and 405 px), and the depth from
  the row pressed Respawn anyway.
- In that turn the menu stood in the usual layout. The near17 layout (menu high and farther, depth ~0.71 m) is proven
  only offline: the regression fixtures are read; it has never been pressed live.
- The current code adds `open_row`: any menu is read for the row before it's closed, and there's one step-back retry.
  It was proven 2026-12-07 06:33–06:42Z in `test_wall_respawn.py` (runs/wallrespawn.log): 3/3 READY from against the
  board's wall (route, then 2 s into the wall). Runs 2 and 3 started with the wall filling the view (0–1 feature
  matches).
  - In that turn the classifier named the menu correctly every time. The near17b case (the Quick Menu, 750 px at a
    slant, called "main menu") is proven only offline, by the fixture test. The step-back retry never fired live.
- Earlier versions, superseded:
  - 12-06 20:54/20:57: 3/3 (old box reading, depth search).
  - 12-07 boardview3/4: 10/10 (calibrated-box press).
  - 12-07 04:49Z: 1/3. The scale came from a derived Safety distance; 0.54 m missed twice.
  - near17 03:55Z: 0/3. No row read: the menu was high, with the holiday banner.

Traps learnt:
- The world sends an avatar that walks into the forest's edge back to the spawn by itself.
- A plain left-stick walk sometimes does not move the avatar; with `stick_touch` held it does.
- Aimed at 1.0 m, the beam crossed the button and ran on, and the press did nothing.
- 12-07, at the board's spot: the beam crosses the zebra rug and its end reads wrong (short at 0.52, a believable
  24-26 px at 0.58, which pressed the instance icon below Respawn). Depth now comes from the row's size, not the beam.
- 12-07 near17: the Quick Menu sat high and farther, with the Launch Pad holiday banner and "Previewing Avatar" on
  top. The old panel box held the upper page only, and no Respawn was read on 3 of 3. Regression:
  `python -m unittest test_respawn_row` (regress/respawn/: 3 near17 pictures, 2 old-layout ones, and the board's
  "Respawn Pickups" as a negative).

## Board view (`board_view.py`, 2026-12-07): a comparable look at the board before every build

    python board_view.py --owner <stream> --avatar "SDK: M3 edge marks" [--yaw -7.5]    # in your held turn

Steps, with no OCR:
1. Respawn by the Quick Menu.
2. The fixed route from near6.sh, with both sticks touched:
   - left stick forward 3.5 s;
   - right stick 0.9 for 0.35 s;
   - forward 1.2 s;
   - right stick -0.9 for 0.35 s.
3. Turn fixes by picture. The route's turns are not repeatable, and a 0.05 s pulse turns about 4.5°. So the body is
   turned back after the first turn (against `state/board-mid.jpg`) and at the end (against the reference), only
   beyond 3°.
4. ONE yaw-0 picture judged by the gate.
5. The head at `--yaw` (default −7.5).

The gate (orchestrator 2026-12-07: "a fair, comparable look", not the same spot):
- The reference's words box, mapped into the picture, sits whole inside the middle 70% of BOTH eyes at the reading
  yaw, with a margin. The eyes' asymmetric projections come from driver.cpp.
- The board's scale is 0.8–1.15.
- The board's yaw is within ±5°.

The default reading yaw, −7.5°, centres the words in both eyes. At yaw 0 they stick out of the left eye's right side.

The reference `state/board-view.jpg` is a board_view run, the median one, with no translation overlay. The near16
picture it replaces is kept as `state/board-view-near16.jpg`.

Every run appends its measures (scale, yaw, words box per eye, shift, turn fixes) to `state/board-view.jsonl`, and
prints `BOARD START scale .. yaw ..`. near17.sh puts that line into the turn's note for each build. A NOT READY build
is not run.

Between builds there is no walk-away and no redrop (human3.py `REDROP=0 BOARD_CHECK=0`). Respawn, the route and the
build's own app start already give each build an independent start. The old back/forward redrop never came back to
the same spot, so no back/forward speed ratio is needed.

**Proven live, as coded:**
- 2026-12-07 04:09–04:20Z, `test_near17_start.py`: 3/3 READY. That turn ran exactly near17's start: acquire, then
  `pre --no-app --avatar M3 --no-launch --no-laser --keep-on-fail`, then the `board_view.py` command line 3 times, with
  an after-release12 app started on the stand-in account and stopped between runs.
  - Starts measured: scale 0.946, 0.943, 1.013; yaw −0.2, −4.6, −2.2°; 160–181 s each.
  - `pre --no-app` takes no real-folder baseline, so this turn's app starts weren't watched for real-folder changes.
- Before that, live and superseded:
  - near17 03:55Z: 0/3, no row read (the respawn row finder fixed it).
  - 04:49Z: 1/3, depth from a derived Safety distance.
  - boardview1-4: earlier gates.

**Offline only** (`python rescore_board_view.py`): 14/14 of the boardview1-4 final pictures pass the gate.
- One of the 14 is the reference itself.
- Against the old near16 reference: 11/14.

The translation stream's run is `batch-1206/anchor/tools/near17.sh`; `DRY=1 bash near17.sh` checks it.

## Isolation (2026-12-06, REAL-FOLDER-AUDIT.md)

Every test app runs with `ORBITERS_SETUP_SANDBOX` and `USERPROFILE/HOME/APPDATA/LOCALAPPDATA/TEMP/TMP` in
`vr-sandbox\accounts\<owner>`, seeded once by COPYING the owner's Roaming\Orbiters, Local\Orbiters (without big caches)
and Unity sign-in. At every start (`sandbox.app_account`): `sessions_dir`/`raw_captures_dir` point into the account,
`picture_folders` outside it are dropped, the FPS booster is Off (a turn applied its SteamVR scale 0.85 to the live headset
settings), openvr's paths file is a private copy (Smooth Tracking adds its driver there; through the old link it wrote the
accounts' `orbiters_smooth` into the real list, seen 20:xx, put back by the session's restore). Shared on purpose:
LocalLow\VRChat (game logs, OSC config) and Home\.orbiters-build. Not movable from outside the process: the registry (the app
reads VRChat's PlayerPrefs there, so a private hive breaks a live run) and SteamVR's own settings (written through
SteamVR). They are **watched** (`sandbox.real_watch`): Run/RunOnce values, AppUserModelId, `steamvr.supersampleScale`,
openvr's driver list, and the audit's files (camera-panel-fit, visited-worlds, video-history, avatars-worn(-history),
vrchat-link-asked, booster journal, settings, vr-audio, avatar-states, notification icon, vrmanifest). `post` checks again
and writes `real untouched` or `REAL CHANGED: ...` into turns.log. Not covered: the owner's installed app importing the
test VRChat's logs into his history once the session ends (audit hole 5: needs provenance in the app itself).

## Per-user paths: only through `standin_paths.py` (2026-12-07)

Harness scripts get home, APPDATA, LOCALAPPDATA and the app's folders for a stream only from `standin_paths`:
- `home`, `roaming`, `local`, `app_data`, `app_local` and `settings_file(stream)` point under `vr-sandbox\accounts\<stream>`;
- `environment(stream)` gives a child's environment.
Anything that resolves into the owner's real per-user app folders raises `RealPath`, junctions included. Those folders are
the whole real Roaming, `Local\Orbiters*`, `Documents\Orbiters`, `~\Orbiters` and the real profile itself. "Real" comes
from Windows' known-folder API, not from the environment.

`pre` checks the children it starts:
- it starts the film probe and OCR's PowerShell on the stand-in environment;
- it refuses (NOT READY) when the environment the app would get still points at the real home.

Routed scripts:
- writers: `tools/camera-translate/sess.py` and `sess_common.py`, which wrote the REAL settings.json, and
  `batch-1206/anchor/tools/settings_translate.py`;
- the VRChat log readers `wear.py`, `preflight.py`, `cf-tools/proof.py`, `cp3-tools/cp.py`, `batch-1206/anchor/tools/vrc_port.py`
  and `wear_auto.py`;
- `batch-1206/sandbox-cluster/press.py`, whose build root now comes from `standin_paths`.

Left as they are:
- Read-only: `near5/6/7.sh`, `session-1207.sh` and `test3.sh` only `ls` and `grep` VRChat's logs and `.vrca`.
- The sandbox's own tree: both `build-film.ps1` write only into `.orbiters-build\vr-sandbox`.
- Real files on purpose: `sandbox.py`, the controller's journalled backup and restore of SteamVR and the app, and
  `repair-real-folder.py`, the owner-approved repair, which writes only with its flags.
- The harness's own Python children: `test4.py` runs `preflight.py` with the real environment, because the controller
  needs it.
- Not this machine's harness: `pi-build.sh` uses the Pi's `$HOME`, and `tools/mac-*` are product-repo copies inside source
  worktrees.
- No direct uses found: `cf5-*.sh` and td.

Never `shutil.rmtree` an account in Python 3.10: it follows the LocalLow\VRChat and .orbiters-build junctions. `rmdir` the
junctions first.

## Guards (EAC, launches)

- `pre`/`acquire` check EAC's `DeleteFlag` FIRST. If it is set, the message is "reboot needed" and nothing starts.
- `acquire --cold` needs `--cold-approved "<who, why>"`. A shutdown that would close VRChat needs `--approved "<why>"`.
- Launch budget: 20 EAC driver installs since boot, and 8 sandbox launches per day (counted from the later of midnight and
  the boot). Over budget: NOT READY.

## Controller switch 2026-12-07: rolled back; nothing changed for streams

- **What was tried.** The orchestrator approved switching the controller to the harness code (`b1207/bridge-harness-1` at
  282e2589). The harness controller started, launched and was READY with M3 and respawn (VRChat 44852).
- **Why it was rolled back.** Its warm turns refused every live game with `no_owned_game`: VRChat writes a
  `Joining or Creating Room:` line after the instance line. That is fixed in 37a60805 on the private branch, which is not live.
- **Where it stands.** The proven controller is back (VRChat 23340). `preflight.py` is unchanged and still imports the
  proven `sandbox.py`.
- **Not for streams.** `preflight-h282.py` is a private copy for the next qualification only.
- **Leftovers in the sandbox root.** `fixture-inventory.json`, `previous-approved-launch.json` and one used approval file
  stay. The proven code ignores them. The harness's next launch is a `cold_restart`, which needs its own approval.

## After a reboot (runbook)

1. Check four things:
   - `DeleteFlag` is absent (`reg query HKLM\SYSTEM\CurrentControlSet\Services\EasyAntiCheat_EOSSys`);
   - SteamVR is on the owner's config (no `orbiters_sandbox` in openvrpaths or steamvr.vrsettings);
   - the owner is not in VR;
   - C: has more than 30 GB free.
2. sandbox-preflight's turn goes FIRST: ONE launch, `test4.py` (five starts), M3 worn, and VRChat never closed afterwards.
3. Then the streams, in the orchestrator's order. Each runs `pre ... --avatar "SDK: M3 edge marks"` (it skips the wear
   while M3 is worn), then `post`. No cold acquire without the orchestrator's approval.

## `post`

Releases the turn through the sandbox (which stops your app, releases every input, start poses, VRChat camera off, closes
and checks the menus), leaves VRChat running, and appends one line to `turns.log`:
`<end> <owner> start <t> end <t> held <min> | READY or NOT READY: <reason> [| note] | left: VRChat <pid>, avatar <id>, app
stopped, main menu ..., quick menu ..., start poses, inputs released, camera off`.

**Account trim (2026-12-07):** after the release, `post` trims your stand-in account (`sandbox.trim_account`) unless you pass
`--keep`. It deletes the app cache (`Local\Orbiters\Desktop\cache`) and MCB's `Data` (the Unity tool's mesh blobs, which the
app never reads). It keeps settings, logs, flight records and the sign-in. The translation models are hard links to one
read-only copy in `vr-sandbox\shared\Models`, so all accounts share 0.7 GB instead of holding 0.7 GB each, and a new
account gets them without a download. A recursive delete of an account removes only its own links. Each account used to
grow to 2.5 GB. Never `rm -rf` an account: it holds junctions to `LocalLow\VRChat` and `.orbiters-build`.

## Film probe for your own runs

`motion-probe.exe` keeps native frames of both eyes (2 GiB cap). For longer films:

```
C:/Users/Enzo/.orbiters-build/vr-sandbox/film-probe.exe <prefix> <frames 3..240> <seconds> [scale 1..4 = 2] [left|both = left] [jpeg quality, 0 = PNG = 90]
```

It writes `<prefix>-NNN-left.jpg` and `<prefix>-motion.jsonl` (same keys as motion-probe's manifest: head, hands, qpc
times; plus scale/width/height). Half size, left eye: 441 frames fit at 2112x2304 (30 frames over 2 s: 9 MB, worst gap 79 ms, 4 s with encoding). Build: `powershell -File build-film.ps1`.

## Traps this does not cover

- The avatar's place in the world: the shared VRChat cannot respawn; a fresh spawn needs `acquire --cold` (a launch).
- Translation anchor liveness (Eyes values moving with an 8 cm lean): `batch-1206/anchor/tools/live.py`.
- Motion-probe timeouts on a loaded PC: catch them in your harness.
- **TaskStop does not stop child shells** (2026-12-06 13:45, b1206): stopping a Bash task kills only its outer shell; a
  `bash yourchain.sh` under it lives on (in a wait loop, say) and can take or release a turn later. A turn released in the
  middle of a cold start orphaned SteamVR and blocked every holder until a restore by hand. Run chains so they can be
  stopped as a whole: write the chain's Windows pid (`cat /proc/$$/winpid`) to a file at its start and stop it with
  `taskkill //T //F //PID <pid>`; check `Get-CimInstance Win32_Process` for the script's name before starting a replacement.
- Paths under `MSYS_NO_PATHCONV=1`: `preflight.py` fixes `/c/...` and `C:\c\...` for its own arguments only.
