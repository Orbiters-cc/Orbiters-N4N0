# Calibration check (batch 1227)

The calibration check measures how well the overlay's tools stay on VRChat's elements while the head and hands move: the camera's
tools on VRChat's camera panel, the hand player on its screen, and translations on the world's text. It records two minutes of
numbers on the shipped build, and an offline scorer reads the file. The code lives in `crates/orbiters-desktop/src/calcheck/`
(`mod.rs` recorder, `diff.rs` differential picture, `motions.rs` the seven motions, `score.rs` scorer). The headset card is in
`overlay/calcheck_guide.rs`.

## Making a recording (any headset, any streaming chain)

1. Start SteamVR and VRChat as usual. Wear an avatar with N4N0's camera marks if you can; without them, the differential picture
   stays empty but everything else is recorded.
2. Turn on **Settings › Overlay & VR › Calibration check**: in the window's Settings, or in the headset's Settings page
   (All tools › Settings › Menus and headset › Calibration check › Record).
3. In the headset, follow the card under your view. For 8 seconds it says "Get ready" (open VRChat's camera, hold it in front of
   you). Then it shows each of the seven motions slowly, then fast, for 8 seconds each.
4. After two minutes the check turns itself off. The window's Settings shows the file under "Last calibration check" with a
   **Show in folder** button. The file is `%LOCALAPPDATA%\Orbiters\logs\calibration\<number>.jsonl`.

The file holds numbers only: no picture, no name, no id and no text, so it can be sent as it is. The chain it ran on (driver,
headset family, Motion Smoothing setting) is stored as codes.

**Steam Link (Quest over Steam Link, cable or Wi-Fi), Air Link / Oculus Link, ALVR, Virtual Desktop, or a SteamVR headset:** the
steps are the same. Nothing extra needs to be installed or set. With Steam Link, start SteamVR from the headset's Steam Link app
as usual, then turn the switch on from the PC window or from the headset's Settings. If the switch is turned on before SteamVR
runs, the check starts when SteamVR does.

## What a file holds (format 1)

One JSON object per line. The only text is each line's kind `k`; every other value is a number, a list of numbers or `null`. A test
(`calcheck::tests::a_recording_holds_numbers_only`) fails if a string field ever appears.

| k | what | fields |
|---|---|---|
| `h` | header | `v` format, `t` ns (QueryPerformanceCounter clock), `unix_ms`, `hz` display, `drv` driver code, `model` headset code, `ms` SteamVR Motion Smoothing (1/0/-1 unknown), `ss` resolution scale, `v2p` vsync to photons ms, `app` version numbers |
| `f` | one compositor frame (each new frame index once) | `i` frame index, `st` SteamVR system time s, `wgp` VRChat's WaitGetPoses ms from the frame's start, `npr` new poses ready ms, `nfr` new frame ready ms, `sub` submit ms, `pr` presents, `mis` mispresented, `drop` dropped, `rf` reprojection flags, `cfi` VRChat's frame interval ms, `gpu` VRChat's GPU ms, `hmd` the head VRChat drew with, `sv` since vsync s, `hz`, `ph` our prediction horizon s, `pp` the turn's prediction sample, `s` samples at 0, -13.9, -27.8 ms |
| `p` | an element placed | `e` element, `n` index (a translation's slot), `c` code path, `w` why hidden, `m` the 3x4 transform sent (row major) or null, `u` the camera's unit (m per panel unit) or a screen's width |
| `r` | a corrector refused | `c` corrector, `y` reason |
| `d` | a differential look | `e` element, `fi` frame index of the picture (0: unknown), `eye`, `nm` VRChat's marks found, `no` our fiducials found, `px` each fiducial's offset in pixels, `mr` each fiducial's offset in mrad at the eye, `z` depth m, `rms` homography fit px, `mm` the look's offset at the copy's distance (mean of the fiducials' angles x depth, two fiducials at least; else null) |
| `c` | a correction of a shown element | `e` element, `mm`, `deg`: how far it was off when a fresh sighting or reading came |
| `s` | the guide's step | `m` motion (0 ready, 1 wrist roll, 2 wrist turns, 3 around the camera, 4 both, 5 smooth turn, 6 snap turn, 7 sideways), `fast` |
| `o` | VRChat's OSC, once a second | `cam` new `/usercamera/Pose` values, `wr` new wrist values (left, right), `mv` new player-moving values, `addr` OSC addresses known, `rx` heard in the last minute, `hl` heard lately |
| `a` | a turn of the held camera (frame clock 2) | `p` placing (0 nightly.22's, the switch off; 1 VRChat's frame hands, the switch on; 2 the switch on, its clock not known yet or easing), `age` ms between the pose of VRChat's frame on screen and the vsync our picture lands on (null: clock unknown), `re` VRChat's frame on screen is the one of our previous turn (1/0/null), `fps` VRChat's frame rate, `v` the holding hand's speed m/s, `ease` how far over to VRChat's frame hands (0 to 1), `head` the clock's own error: VRChat's head against the head redone from our polls, mm at 0.5 m |
| `m` | summary, one line per placing used, just before `e` | `p` placing, `n` looks, `p50` and `p90` offset mm at the copy's distance, `by` `[rate band, speed band, n, p50, p90]` per band used: VRChat's rate 0 under 25, 1 25 to 40, 2 over 40 fps, 3 unknown; hand speed 0 under 0.3, 1 0.3 to 0.7, 2 over 0.7 m/s. A look counts under the held turn written at most 100 ms from it. |
| `e` | end | `why` (0 time, 1 switched off, 2 size bound, 3 SteamVR ended), `rec` records, `bytes`, `drop` records dropped, `cpu_ms` writer CPU |

A device is `[[x,y,z],[w,x,y,z],[vx,vy,vz],[wx,wy,wz]]` (position, rotation, linear and angular velocity, standing space). A sample is
`[offset_s, head, left, right]`.

Codes:

- Elements: 0 camera tools, 1 hand player, 2 translation.
- Code paths: 0 device carry, 1 marks solve (a fresh sighting placed it), 2 OSC resync, 3 behaviour copy (lying camera, resting
  screen, the world's motion model), 4 eased correction, 5 pinned / pending, 6 hidden.
- Why hidden: 0 shown, 1 not open, 2 awaiting marks, 3 eyes unreadable, 4 menus up, 5 not seen.
- Correctors: 0 eye window (the head moved over the picture's drawing window), 1 camera vote, 2 keeper, 3 resync (reserved), 4 hand
  player, 5 translation (reserved).
- Reasons: 0 other, 1 head moved, 2 hand moved, 3 history unknown, 4 too few marks, 5 width mismatch, 6 far from belief, 7 too fast,
  8 not quiet, 9 stale, 10 unconfirmed.
- Drivers: 0 other, 1 SteamVR tracking, 2 Oculus Link / Air Link, 3 Virtual Desktop, 4 Steam Link, 5 ALVR, 6 Windows Mixed Reality,
  7 Pico streaming, 8 null or test driver.
- Headsets: 0 other, 1 Quest, 2 Quest 2, 3 Quest 3, 4 Quest 3S, 5 Quest Pro, 10 Index, 11 Vive, 12 Pico, 13 Bigscreen Beyond, 14 WMR.

Bounds: two minutes, at most 32 MiB a file (the recording ends at the bound), at most 12 files kept (the oldest removed). The size
measured by the release cost bench is in the batch notes.

### Follow VRChat's frame timing (frame clock 2)

Settings › Overlay & VR › Advanced calibration › "Follow VRChat's frame timing", off by default, kept across restarts. Off, the
held camera's tools are placed exactly as in nightly.22 (the same code; its one compositor record a turn while the camera is open);
a recording then also feeds the shared frame clock from that same record (no call of its own) so its `a` lines carry the frame age.
On, the shared clock reads the record and the tools are drawn with the hand pose VRChat used for the frame on screen, eased over
0.15 s. Comparing one recording made with the switch off and one with it on, both turning around the held camera, reads off the `m`
lines: placing 0 against placing 1 per rate band.

## The differential picture

While a recording runs and the camera's tools show, four small fiducials (our marker: a green disc in a magenta ring) ride the tools
at the panel's corners (`camera_reposition::MARKERS`). A low-priority thread reads one eye's crop around the copy every 200 ms (eyes in
turn). It finds our fiducials and VRChat's N4N0 marks in the same mirror frame, maps the marks to the panel with a homography, and
reports where each fiducial should be against where it is: in pixels and in mrad at the eye (from the eye's projection). Both are in
one picture, so no clock enters the figure.

Rate: one crop of about 1000x600 every 200 ms costs 3-14 ms to read and 2-4 ms to search, at most 90 ms of one low-priority thread
per second and about 12 MB/s of GPU-to-CPU copy, only while recording. Faster would compete with the overlay's own camera looks.

Crops, for developers only: create an empty file named `crops` in the calibration folder. Each look's crop is then also saved
(at most 60 a recording) in `crops-<file>` beside the recording. Without that file, no picture is ever written.

Hand player: no fiducial version. Its measure is "seen against shown" at each sighting of its card (`c` records, element 1). This
depends on the sighting's date, so it is not clock-free.

Translations: the clock-free equivalent is the correction at each fresh reading (`c` records, element 2): how far the translated
text was from the newly read text when the reading arrived. It cannot see errors between readings (about one a second), nor a lead
built up by a smooth turn and caught up before the next reading.

## The seven motions

`motions.rs` holds them as code: wrist roll, wrist turns (yaw then pitch flicks), around the camera (head orbits 90° around a
still panel at 0.5 m), both at once, smooth stick turn of 180° (panel held, a dropped screen and a translated sign in the world,
turning about the pivot 13 cm behind the eyes), snap turn (30° steps), sideways slide at 0.3 / 0.7 m/s. Each runs about 8 s at
about 60 and 200 deg/s. Velocities are exact derivatives (tested).

- The headset guide shows them as a script: `motions::script()`, 8 s to get ready, then each motion slowly then fast.
- Harness: `CALCHECK_EXPORT=<folder> cargo test -p orbiters-desktop --bin orbiters-desktop calcheck::motions::tests::export_keyframes
  -- --ignored --exact` writes keyframes, and `tools/calcheck/play_motion.py` plays one in the VR sandbox during a granted turn.
  Every sandbox figure must say: sandbox controllers report no velocity and the `pose` action eases each segment, so sandbox lag
  figures say nothing of a headset.
- VRChat frame times: `motions::vrchat_frame_ms` cycles 11, 14, 28, 42 and 58 ms, changing every 1.6 s within a motion, with ±12%
  deterministic jitter. The synthetic streams use it, and the keyframes carry it for offline replay. The sandbox cannot set
  VRChat's own frame time.

## Scoring

```
CALCHECK_FILE=<file> cargo test -p orbiters-desktop --bin orbiters-desktop calcheck::score::tests::score_file -- --ignored --exact --nocapture
```

The report (markdown) has:

- the chain;
- VRChat's frame rate, counted from its own frames (compositor frames sharing a WaitGetPoses moment are one VRChat frame) and from
  the presents;
- the frame-time distribution and SteamVR's reprojection counts;
- VRChat's OSC rates, including seconds with no camera pose while the tools showed.

Then a table by **frame-time band** (~11, ~14, ~28, ~42, ~58+ ms; no figure is averaged across bands). It gives:

- presents;
- how well `hmd_pose` is rebuilt from SteamVR's history (the pose twin) and at which horizon;
- the hand's prediction miss at that horizon (mm at a 25 cm lever);
- a fresh per-vsync prediction against the sample VRChat holds for all its presents (mm at 25 cm);
- the differential offsets.

Then a table by motion:

- p50 / p95 / max offset in mrad, and looks lost;
- the longest stretch above 3 mrad;
- head and hand turn rates;
- fresh-against-held;
- sightings;
- counts per code path, and refusals by corrector and reason.

Camera timings: open to shown, take to carry, shown to the first look at or under 3 mrad.

Baseline without a recording, from logs (`vr-test.log`, `translate.log`, `fps-frames-*.csv`):

```
CALCHECK_LOGS=<logs folder> cargo test -p orbiters-desktop --bin orbiters-desktop calcheck::score::tests::baseline_from_logs -- --ignored --exact --nocapture
```

## Cost

Off: every hook is one relaxed atomic load. The sampler makes no SteamVR call. No thread, no file and no overlay exist
(`calcheck::tests::the_sampler_costs_nothing_while_off_and_records_each_frame_once`).

On:

- one `GetFrameTimings` call per overlay turn;
- for each turn that sees a new compositor frame: one controller-role read and four pose reads;
- the writer thread at the lowest priority, and the looker thread (above);
- the guide card, repainted at most once a second;
- four fiducial overlays.

The release bench is `cargo test --release -p orbiters-desktop --bin orbiters-desktop calcheck::tests::cost -- --ignored --nocapture`.
