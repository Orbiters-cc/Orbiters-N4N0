# Provenance of the recovered VR sandbox harness (batch 1227, 2026-12-19)

`night-1119/batch-1207/` (with `sandbox-preflight/`), `batch-1213/` and `batch-1217/` were deleted. This folder rebuilds them
from the session transcripts (Claude Code `projects/**/*.jsonl`; the Codex rollouts of December hold no edit to these files).

## Method

1. `replay.py scan` collects, in time order, every Write, Edit/MultiEdit, full Read and every Bash/PowerShell command that
   touched a harness path or a scratchpad script (147 transcript files, request-copy lines without a timestamp skipped,
   tool ids deduplicated).
2. `sim.py` replays them against `sim/night-1119/...`: Write/Edit, plus the shell edits (python heredocs, `python -c`,
   `sed -i`, `cat >`, `cp`, scratchpad edit scripts). Each script runs under a guard that redirects every path into `sim/`,
   refuses any open outside it, and blocks process, network and sandbox imports. The Bash tool halves backslash pairs, so the
   replay does too (`HALVE=pairs`: the only setting with zero mismatches).
3. Every full Read in the transcripts is compared with the replayed text at that moment (`report-sim.json`, `sim.log`).
   "exact" = every later Read matched byte for byte. "bridged" = an earlier Read differed and a later full snapshot (Write or
   full Read) replaced the gap. "unchecked" = replayed text never re-read after its last write.
4. The output is deterministic, and the 12-07 21:00 state equals the final one except `wear.py`'s 12-14 02:02 python edit
   (replayed, confirmed by the 12-14 Reads).

## Files (sandbox-preflight/ and batch-1213/tools/)

"last change" counts Write/Edit only; wear.py's real last change is the 12-14 02:02 heredoc edit.

| file | last change (UTC) | Writes | Edits | matched Reads | last Read | status |
|---|---|---|---|---|---|---|
| audit-notes.md | 2026-12-06T17:40 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| batch-1213/tools/announce_turn.py | 2026-12-12T12:29 | 0 | 1 | 1 | - | 1 Read mismatches, 0 lost edits, last 2026-12-12T12:29; never re-read after its last write (replayed text, unchecked) |
| batch-1213/tools/demobuild.cs | 2026-12-11T22:16 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| batch-1213/tools/frames.py | 2026-12-12T05:35 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| batch-1213/tools/ghosts.ps1 | 2026-12-12T01:46 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| batch-1213/tools/live.py | 2026-12-12T15:24 | 1 | 2 | 3 | 2026-12-12T14:05 | 1 Read mismatches, 0 lost edits, last 2026-12-12T14:05 |
| batch-1213/tools/mdns_probe.py | 2026-12-12T12:21 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| batch-1213/tools/pre_far.py | 2026-12-12T01:35 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| batch-1213/tools/stacks.py | 2026-12-12T14:44 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| batch-1213/tools/wear_far.py | 2026-12-12T01:29 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| board_view.py | 2026-12-07T02:29 | 1 | 17 | 19 | 2026-12-07T02:28 | exact: every later Read matched |
| build-film.ps1 | 2026-12-06T12:05 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| diag_camera.py | 2026-12-06T12:26 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| film_probe.cpp | 2026-12-06T12:05 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| ocr.ps1 | 2026-12-06T13:24 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| preflight.py | 2026-12-07T09:59 | 1 | 29 | 47 | 2026-12-07T13:39 | exact: every later Read matched |
| readme.md | 2026-12-07T20:46 | 1 | 14 | 20 | 2026-12-07T20:45 | exact: every later Read matched |
| real-folder-audit.md | 2026-12-06T18:38 | 0 | 0 | 0 | 2026-12-06T18:38 | exact: every later Read matched |
| rescore_board_view.py | 2026-12-07T02:15 | 2 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| respawn.py | 2026-12-07T05:21 | 1 | 11 | 14 | 2026-12-07T03:33 | exact: every later Read matched |
| runs\b1206-sandbox-cluster-isolation.md | 2026-12-06T17:14 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| standin_paths.py | 2026-12-06T23:26 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| test1.sh | 2026-12-06T12:11 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| test2.sh | 2026-12-06T12:26 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| test3.sh | 2026-12-06T13:28 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| test4.py | 2026-12-06T15:59 | 1 | 2 | 3 | 2026-12-06T15:59 | exact: every later Read matched |
| test_board_view_live.py | 2026-12-07T00:34 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| test_dry.py | 2026-12-06T15:15 | 1 | 2 | 2 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| test_near17_start.py | 2026-12-07T03:38 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| test_preflight.py | 2026-12-06T13:26 | 1 | 2 | 2 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| test_respawn_live.py | 2026-12-06T20:36 | 2 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| test_respawn_row.py | 2026-12-07T05:25 | 1 | 1 | 1 | - | 1 Read mismatches, 0 lost edits, last 2026-12-07T05:25; never re-read after its last write (replayed text, unchecked) |
| test_standin_paths.py | 2026-12-06T23:26 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| test_wall_respawn.py | 2026-12-07T05:28 | 1 | 0 | 0 | - | exact: every later Read matched; never re-read after its last write (replayed text, unchecked) |
| wear.py | 2026-12-07T19:02 | 2 | 20 | 35 | 2026-12-14T20:02 | exact: every later Read matched |

Summary: preflight.py (47 Reads), wear.py (35), README.md (20), board_view.py (19), respawn.py (14) are exact and checked.
Three files were bridged by a later snapshot: batch-1213 `announce_turn.py`, `live.py`, and `test_respawn_row.py`.

## Not recovered (never in a transcript as text)

- Pictures and fixtures: `regress/*.jpg` + `regress/labels.json`, `state/spawn-view.jpg`, `state/board-view.jpg`,
  `state/board-mid.jpg`, batch-1206's `anchor/shots/near16-aim-left.jpg` (board_view's seed). `test_dry.py`,
  `test_respawn_row.py` and `test_preflight.py::test_menu_panel_and_patterns` fail without them.
- Logs: `turns.log`, `runs/*.log`, `shots/`.
- `preflight-h282.py`, `preflight-hf4f.py` (staged variants, never promoted).
- `batch-1217/` (player-track live tools): no recoverable state here; media/tools callers that import it stay broken.

## Other pieces in this folder

- `vr-sandbox/`: copy of `bridge/vr-sandbox/` from the bridge-private worktree, including its uncommitted fixes
  (`installed_app_env()` strips the test switches before the owner's app restarts; `_seed_tree` skips `vrchat-session*`;
  the test for it). `restorer/sandbox.py` is byte-identical. 176 unit tests pass offline.
- `batch-1213/tools/`: the 12-11/12-12 tools (one_start, mdns_probe, frames, announce_turn, live, pre_far, wear_far, stacks,
  ghosts/ghostwatch/small .ps1, chain/hang_loop .sh).
- New in batch 1227 (not recovered): `sandbox-preflight/turncheck.py` (read-only READY check before asking for a turn) and
  `calcheck-client/client.py` (the `Bench` shim `tools/calcheck/play_motion.py` loads; the old `vr-sandbox/client.py`
  goes through the bridge MCP and a path that no longer exists).

## Notes

- `preflight.py` and `test_preflight.py` keep the stand-in test account's user id (an operational constant, not the
  owner's). `audit-notes.md`, `real-folder-audit.md` and `runs/` name the owner's own ids: they stay local, never committed.
- `preflight.SB` points at the bridge-private worktree's `bridge/vr-sandbox` (the controller in use), not at this copy.
- 2026-12-20 round 11: r10/r11 turn scripts set pipefail (round 11 printed MAIN: READS from the filter's status while the check said NOT reading)
- 2026-12-20 camera-solve round 2 (b1227/camera-solve, launch 6 of 8): `camera-held/held_film.py` (several test apps in one hold, held
  right, each run a fresh recorder over the guide's schedule with half the motions, every played motion filmed by film-probe, sheets
  with frames masked where the app measured no panel); `camera-solve/turn.sh` (turncheck, START, pre, five runs, post, approved
  shutdown, vrsettings and process checks, pipefail) and `build.sh` (the four test apps in the release lane).
- 2026-12-20 camera-solve round 3 (no VR): launch 6's recorders never started because a start clears `calibration_check` since
  nightly.9. `camera-held/calswitch.py` turns it on over the test app's own link (hello as `orbit`, the Settings row's patch; refuses
  any exe outside vr-sandbox; `self-test`); `held_film.py` uses it at every start instead of writing settings.json;
  `camera-solve/turn.sh` runs a dry run before any VRChat launch (SteamVR-only acquire, each staged app must log "calibration check:
  recording", else post + approved shutdown + FINISHED line); `wear.py` knows `SDK: PlayerB1217` by `N4N0/Player/Open` (unproven
  live); TURN.md rule.
- 2026-12-21 camera-solve round 3 turn (launch 1 of the day): dry run passed (all three apps recorded), then pre NOT READY: the
  M3 tile was selected but OCR never read "Apply" (two tries). `wear.py placed_apply`: Apply placed under this avatar's name read in
  Apply's column, where every live wear found it (0.71, 0.47); VRChat's log still decides (offline `test_placed_apply.py`).
  `turn.sh`: after pre NOT READY, approved shutdown and the vrsettings check (pre had left SteamVR and VRChat running).
  `camera-held/score_d.py`: per-motion offsets from the "d" looks, which main and the joint solve both record.
- 2026-12-21 camera-solve round 3, offline after launch 2: every look "unplaced" from 4 s into the stick turn on was the app paused
  by SteamVR reading the headset as taken off (10 s after the last wake; the 1 mm sway did not count). `held_turn.py`: sway 1 cm
  and 2 deg at 0.5 Hz from the film's lead (`sway_until`), `test_sway.py`; `held_film.py awake-check` in the dry run; every run now
  opens VRChat's camera fresh and takes it (main's fast run had started with it in hand and never took it); `film_offsets.py`:
  film-true offsets from our fiducials and N4N0's marks, no look record needed (`self-test`).
