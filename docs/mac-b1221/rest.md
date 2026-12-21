# Calls, Footprint and camera checks on Apple silicon

Debug work on top of `407ca8983`, **sandbox, not the game**. No live sign-in, game, headset or release. Local logs and pictures are under `/Users/blackorbit/Orbiters-N4N0/target/mac-1221b/rest/`. Durations include waiting for the shared Cargo target.

| Surface | Mac behavior | Evidence and limits |
| --- | --- | --- |
| Calls | The VRChat sign-in in Settings takes precedence. Without it, Calls uses the same identified player as Home, only for the current Home process. The signed-in account alone supplies its matching friend IDs. A change of identity wakes Calls before the five-minute friends refresh. | `mac_calls_find_the_vrchat_sign_in_without_a_game` and `mac_home_exposes_only_its_live_player_for_linking` cover sign-in, the Home player, sign-out and process exit. A real linked account and another person are needed for a call. |
| Footprint | The service and its registered children now use physical footprint from `proc_pid_rusage`, CPU time converted from Mach ticks and thread counts from task info. The card previously took resident memory from sysinfo separately from the empty Mac process scan. Both the window and panel omit GPU columns. Graphics charged to a process already contribute to its footprint. | `mac_scan_measures_this_process_like_the_kernel` brackets the scan with direct kernel reads in its own test process. `processes_are_read_only_while_a_panel_shows_them` exercises the service and its published rows. The CPU column gives a share of the whole computer and the equivalent in cores. Activity Monitor counts a full core as 100%. No game performance measurement. |
| Two reported failures | Both failed on the requested `dc6bc2212` base. The tools test saw a label containing a Windows directory. The hand screen test expected avatar playback through a Windows-only player and SteamVR. | `base.log` records the two existing tests unchanged plus the two new failing tests with the original account lookup extracted into a method. The joined branch already includes `b87ab9c06`, which keeps both original assertions on Windows. The local origin/main tracking reference had moved to `c33bd8052`. |
| Stream camera | The engine's Direct3D sender was listed, recorded, stopped, reopened at another size and disconnected. Waiting for an absent name did not read another sender. | All 11 checks passed in `spout.log` with a private Wine prefix. |
| Camera tools | The engine window showed the column, handled a 3D request without clicking through, hid it on Close and restored it on reopening. | All 15 checks passed in `overlay-camera.log`. The app and capture binaries came from `407ca8983`. These checks use a synthetic sender and recorded menu images. |

## Checks

| Log | Result |
| --- | --- |
| `base.log` | Four failures as expected, 379 s including compilation, 0.68 s in tests. |
| `joined-build.log` | Desktop and capture debug binaries built in 181 s. |
| `spout.log`, `overlay-camera.log` | Passed in 44 s and 29 s respectively. |
| `focus.log`, `focus2.log` | First compile in 112 s found two incomplete screenshot fixtures. After updating them, 43 tests passed in 386 s including about four minutes waiting for Cargo, 7.34 s in tests. |
| `script.log` | Could not run `bash scripts/linux/check.sh mac` on macOS. Its Windows Git Bash `pwd -W` and prepared stand-in compiler are unavailable. |
| `i18n.log` | `cargo test -p orbiters-i18n` passed 22 tests in 254 s including about 245 s waiting for Cargo. |
| `build.log`, `build-refocus.log` | Debug desktop builds passed in 127 s and 363 s. The second waited about five minutes for Cargo. |
| `overlay-full.log`, `overlay-quick.log` | The first full run reached the camera and failed seven earlier checks in 307 s. A focused run in 68 s reproduced the page loss when switching apps. |
| `overlay-final.log` | All 173 checks passed in 290 s on the real Mac window server with the engine at 1323 × 860, 45% render scale. The watchdog termination in this log is the deliberate hang test. |
| `mac.log` | `cargo check --workspace --all-targets` passed natively in 175 s including roughly 100 s waiting. |
| `windows.log` | `cargo check --target x86_64-pc-windows-gnu -p orbiters-desktop --tests` passed in 272 s including about 225 s waiting. No Windows execution. |
| `core.log` | Mac process and VRChat account tests passed 14, ignored 1 in 95 s, 1.17 s in tests, at least 70 s waiting for Cargo. |

## Why the panel check stopped

The script tried to open a sheet still named Talk in the script but now named Social in the app. The scroll log still calls this surface Talk. The lab also ran screen capture and PNG analysis on the panel event loop. While YouTube held the keyboard, that could trip the 1.5 s watchdog. The script then tried to unpack the missing client dimensions. The lab now measures pictures off the event loop, with a separate request number for each picture. The script checks the target before clicking, stops that step on a missing reply, and verifies the logged gestures by their actual surface name.

A separate Mac issue appeared during the full run. About 615 ms after the engine lost focus, a gap in frames closed the Quick Menu and lost its page. The Mac now uses the shared menu state to retain the page without taking input while another app is in front, then checks the menu again on return. The final run verified both keyboard transitions, stacking, input handoff and recovery. No pointer override was used.

I reviewed the window screenshots `window/<language>/mac-calls-account.png` and `n4n0-footprint-c5.png` in English, Spanish, French, Japanese and Brazilian Portuguese (37 s total). The guidance fits and the process rows have memory, CPU and thread columns. The French panel `panel-shots/fr/orbit-mac-footprint.png` uses the same tab row and margins as `orbit-mac-settings.png` (panel screenshots in 6 s). The camera column in `panels-final/camera.png` has separate 3D controls and Close. No release GPU tour or overlay soak ran under the debug-only instruction.

## Full desktop suite

One run of `cargo test -p orbiters-desktop --bin orbiters-desktop -- --test-threads=6` in a private home on `2d4c9bcb6` (`suite.log`). 3,810 passed, 6 failed, 74 ignored. Elapsed 1,591 s, including about 320 s waiting for Cargo and 1,044.04 s running tests. The new Calls and kernel comparison tests passed. So did the Footprint service, refocus, Mac panel detection and dashboard tests.

Four of the six failures in [the earlier audit](logic.md) are desktop tests. All four failed here. The other two, core `app_log::tests::every_value_of_a_log_line_is_given_to_the_macro` and xtask `tests::every_program_gives_the_release_version_at_start`, are outside this command.

| Desktop failure | Comparison |
| --- | --- |
| `layers::no_file_reaches_above_its_layer` | Same four dependencies in app, IPC, the stand-in bench and the capture page. |
| `unseen::no_message_goes_to_a_stderr_nobody_has` | Same world tools and upload preparation writes. |
| `unseen::no_lock_gives_up_after_a_panic` | Existing lock sites including the Windows process scan and shared scan cache. |
| `overlay::orbit::zones::tests::on_the_desktop_the_camera_s_column_is_left_of_its_panel_and_clear_of_vrchat_s_parts` | Same top edge assertion at 1280 × 720. The engine check used a different size. |
| `perf::own::tests::this_process_is_measured` | Also failed under load in the earlier audit, outside its six repeatable failures. Here physical footprint was 256.8 MB and resident memory was 219.2 MB. Compressed pages can make the former larger. The test assumes the opposite. Passed alone in 0.66 s (`retry-memory.log`). |
| `controller::obelisk_cli::tests::home_s_start_asks_for_its_render_scale_and_the_bridge_s_for_the_whole_size` | Outside the earlier list. The fake 0.1.6 program's argument file was read after just the first line, `steam`. The completed file contained all seven expected arguments. The reader accepts any newline at the end of the file while the script writes it. Passed alone in 0.38 s (`retry-cli.log`). |

The shared test executable was replaced on disk at 18:15:36, after the four dashboard children had started at about 18:10. The isolated retries used the copy saved at the start of this run. No assertions were changed for these failures. The full run remains red.
