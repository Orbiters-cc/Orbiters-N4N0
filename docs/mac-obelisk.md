# macOS and Obelisk

Moved verbatim from AGENTS.md on 2026-12-12. AGENTS.md keeps the one rule every change needs; the detail is here.

- **Windows and macOS (Apple silicon only) are both shipped.** Whatever VRChat gives on the same computer (SteamVR, its log)
  has nothing to read on a Mac (`orbiters_core::osc::VRCHAT_RUNS_HERE`), and a new feature that needs it is hidden
  there; one that goes over OSC talks with the VRChat Home started on that Mac (on its loopback, `controller/lan.rs`), else with
  the one on the network (`orbiters_core::lan`). **Its stream camera is the exception**: from obelisk-cli 0.1.15 on the engine
  publishes it to a start that asks (`obelisk::host_options`: Home's, with the setting on and an engine whose `status` names the
  options; with neither, a start is word for word the one of before) (`orbiters-spout`'s `mac.rs`, `docs/photos-and-captures.md`), and what needs it asks `here::camera_frames()`, never
  the build. During a Home session `host_features` decides what was enabled, not the requested flags. With the setting on
  but no shared textures, only a notice appears beside the camera instead of the video and 3D tools. It reads the session Home started alone, read-only, and connects
  only while something consumes (`tools/mac-spout/check.py` runs it on the engine's own Direct3D with no game). Native code goes behind
  `cfg(target_os = "macos")` beside the `cfg(windows)` path. `cargo xtask` on a Mac makes the Mac's release:
  `target/dist/<version>/Orbiters-N4N0-<version>-macos-arm64.dmg` is the build to give (see `docs/releasing.md`).
  VRChat itself does run on a Mac, one game at a time on the profile chosen on Home (`vrchat_launch::SEVERAL_HERE`; every start of
  Home's carries it, a restart included, with no argument saved in the engine; an account is learnt only from that launch's own log;
  every start carries its place, private ones included, on any number of profiles (owner's rule 1, 2026-12-03, "Owner decisions"
  below; `vrchat_launch::way`); "Several VRChat accounts on one computer" below),
  started by N4N0 through
  Obelisk's engine without its window: `obelisk-cli`, built
  from the fork github.com/Orbiters-cc/Obelisk (branch `cli`, GPL-3.0, its `docs/CLI.md` is the contract), a separate
  program N4N0 downloads from that fork's releases and runs (`orbiters_core::obelisk`, `controller/obelisk_cli.rs`).
  Nothing of N4N0 goes into the fork, and none of the fork's code into N4N0.
- **Home and the bridge require obelisk-cli 0.1.16 or later.** Home updates an older program before Play. Each start reads
  `status` anew. When `voile.repair_pending` is true or any `voile.engine_files` entry is not `ours`, Home runs `engine repair`
  first, then reads `status` again even on failure. Only a successful repair and a fresh check let Play proceed. It asks for
  the current `play_options`, never the forecast `play_options_after_repair`. Missing repair fields mean unknown.
- **Every change keeps `cargo check` passing for the Mac** (main did not compile there from 0ee59341 to 2026-11-25; the tag 0.3.10 does
  not). From Windows: `scripts/linux/check.sh mac` (`setup` first; it type-checks without a Mac); what is Windows' alone stays behind `cfg(windows)`.
- **The Orbiters menu around VRChat's is on a Mac too** (`overlay/orbit/desktop_mac`, `docs/orbit-overlays.md`, "On a Mac"): the same
  parts and detectors as Windows' `desktop.rs`, which is not to be edited for a Mac (its tests cannot run here: share through
  `desk_shared.rs`, and check with `cargo check --target x86_64-pc-windows-gnu -p orbiters-desktop --tests`). Ordinary panels of ours over
  the engine's window, and nothing else: no event tap, no Accessibility, nothing sent to the game or `wsd`, no pointer warp while
  the game holds it, and **never windows that together cover all of the game's** (macOS stops showing it: `panel::uncovering`).
  **No key points** with obelisk-cli 0.1.15 or later, when the start asked for it (`--free-pointer`, as above): its engine lets the mouse go where VRChat does (the Quick Menu) and says so on a
  read-only channel (`desktop_mac/channel.rs`), and the ring round the wheel, which holds the mouse, is picked by pushing past its rim
  (`gesture.rs`: its thresholds keep ordinary use of the wheel from ever picking ours; never let a click confirm). The game keeps its
  keyboard but while a text field of ours is up. Left Option is for an engine from before only. Screen Recording is the one
  permission (Input Monitoring only if macOS hides the keys without it). Translation runs there too (`docs/translate.md`, "On a
  Mac's desktop"). Hidden there: the corner's cards and mismatch buttons (and the camera tools, but not the notice, when the engine does not give VRChat's camera). `tools/mac-overlay/check.py` runs it over the engine's real window server
  with no game, only while nobody uses the Mac.
- **Home's Play on a Mac** (`obelisk_cli::Play`, which every start of a game shares): one at a time, none within 80 s
  of an early end (one the player quit, by its own log, picture and exit code, is no failure and its wait is said as closing:
  `obelisk_cli::early_end`), by this run's exit, a deadline on the boot clock (`kern.bootsessionuuid`) and the engine's records; a record
  that cannot be read holds starts 80 s from first sight, then is history, except the current session's, which Home names with a
  **Set aside** button: never a lock for ever, never "nothing"; one slot for the computer, a lock beside the gate's file, held from
  before the gate is read again and the start decided until how its game ended is known and kept, also against this very N4N0, and
  while the wait after an early end cannot be written, until that wait is over; the lock's own file says a start from before it is
  made, so that an N4N0 that dies leaves it as an early end to whoever takes the slot next. A stall, a quit that does not finish or
  a lost renderer of any session the engine runs is captured once (`controller/incident.rs`, `<logs>/incidents/`, Settings' Log says
  where): look there before guessing. VRChat's freeze about 5 s after the avatar loaded was Neptune's render server refusing an
  upload over 64 MiB: fixed in Orbiters-cc/neptune (branch `orbiters`) and shipped by obelisk-cli 0.1.4's engine patch (the fork's
  `docs/CLI.md`, Graphics). A real game on this Mac: at most a few starts, never one within 80 s of an early quit, close it
  when done (`obelisk-cli steam quit 438100 --wait 60`), and know each start signs the owner's Steam in here and out on his PC.

- **Play in VR on a Mac is experimental** (batch 1253): a Meta Quest over a USB cable or Wi-Fi, all of its work done by obelisk-cli (its `docs/CLI-VR.md`
  is the contract, 0.1.17 or later). Home has the second Play button when both hold: the switch "VR on this Mac (experimental)" (`LaunchSettings::mac_vr`, off by
  default) and an engine whose `status` names `--vr` in its play options (`MacVr::plays`; an older program changes nothing).
  `VR_HERE` stays false on a Mac: it means SteamVR's rows and the Windows tools, so ask `MacVr::plays` only where the two ways to play are offered.
  A press opens the guide at once (`pages/launcher/mac_vr.rs`, kept in Home's own state as `launcher::State::vr`). It reads `vr status` every 2 s, leads through what lacks
  (`orbiters_core::mac_vr` says what comes next), starts VRChat by itself once nothing does, says when the app has to be opened in the headset, and stays until the engine's
  `vr` events count frames. A VRChat on the desktop is closed first, and the wait after an early end is waited for. A start that came to nothing (`MacVr::stopped`, whatever
  asked for it) leads back to the step that lacks; with nothing lacking, the next start is the person's press, never a loop.
  The engine sees no headset with a cable that only charges and with Developer Mode off alike: at those two steps N4N0 looks itself whether a Meta device is on the Mac's USB
  (`mac_usb.rs`: IOKit's list, the maker's number alone). None: the cable; one: Developer Mode. Where nothing is seen, "It is plugged in" still goes on.
  **A start asked for in VR never becomes a desktop one** (batch 1263): `launcher_play_by_hand` refuses it with words, and a set-up on the way keeps the mode. An engine whose
  `status` gives no answer is not one without VR: `MacMachine::status` keeps the last answer (asked again after 15 s), so Home's two buttons do not turn into one under a
  press. A start nobody chose a mode for asks `LaunchSettings::mode_again`, not `last_mode` (whose default is VR).
  Each press and decision is a line in the log ("Play in VR: …", "VRChat's start: …"): modes, steps and known codes only.
  Nothing is downloaded, and nothing goes on or off the headset, without that button's own press.
  Parts older than the program (`pack.update`) are the first step again, as an update. The address of Google's terms is the program's only when it is Google's own (`Tools::terms`).
  A VR start says `--render-percent 100` (without it the engine takes the percent saved for the installation) and VRChat's 100 × 100 window; never `--no-vr`.
  VRChat saves that tiny size, so the next desktop start says the screen's (`obelisk::game_arguments_after`). While it waits for the headset, Stop ends N4N0's own
  obelisk-cli process, which counts as no early end. Panels over the game are off in VR (`panels_wanted`).
  Pictures: `--screenshot <folder> --only mac-b1253`.
  **Over Wi-Fi** (batch 1268, obelisk-cli 0.1.18 or later: its `status` names `--vr-link`): no cable and no Developer Mode, with the app Orbiters VR from Meta's store. The guide
  asks first how to connect (`LaunchSettings::mac_vr_link`, none until asked; also in Settings) and then has four steps of its own: the parts (without Google's tools), the app, the
  pairing (`vr wifi pair`, six digits typed here), the start. An older engine: nothing of it shows, all as before.
  The app's page at Meta comes from `invitation.json` at the engine's releases (`mac_vr::INVITATION`), so it changes without a new N4N0 or engine: asked for once in a run and every few
  hours, only with VR on, remembered, and opened only on Meta's own domains (`mac_vr::metas`). No address and no paired headset: Wi-Fi is not offered (`MacVr::offers_wifi`).
  A start keeps the way that was chosen: Wi-Fi the engine or the invitation no longer gives is said and asked about (`MacVr::asks_link`), never swapped for the cable or the desktop.
  macOS asks about the local network only once "Pair the headset" or a start over Wi-Fi was pressed. The digits, the invitation's address and a headset's name or id are in no log
  (`PairCode`, `Paired`). Every test runs with `OBELISK_VR_LINK=loopback` and a stand-in engine. Pictures: `--only mac-b1268`.
  **The headset's picture** (`LaunchSettings::mac_vr_quality`; obelisk-cli 0.1.20 or later, whose `play_options` name `--vr-quality`) is chosen in Settings and in Home's launch options, and
  goes with every start in VR. An older engine: no choice shows and nothing is said to it.
  **What the headset says before the game's picture** (the engine's `docs/PANEL.md`; only what its `status` names in `vr_features`): with `words`, each start writes
  `headset-words.json` beside the tools (`controller/headset_words.rs`: the person's language, N4N0's own reasons for the codes it knows) and passes `--vr-words`.
  **Home in the headset without VRChat** (`panel`; `LaunchSettings::mac_vr_lobby`, off by default, offered once a headset is paired over Wi-Fi): the service keeps
  `obelisk-cli vr lobby --panel <file>` (`controller/headset_lobby.rs`), which opens a UDP port for paired headsets. Nothing else may start it: `MacVr::wants_lobby` is the only
  yes. It ends with the switch, as N4N0 quits, and before the engine, its parts or the pairing change (`Lobby::hold`); one that fails is made again after 5, 20, 60, then 300 s.
  While a headset is there a process of its own (`overlay/headset.rs`, `--headset-panel`) draws the page of SteamVR's dashboard tab (`overlay/tab.rs`) into the panel's file
  (`orbiters_core::headset_panel`, the other side's `common/vr_panel.h`) and turns the hands into egui's pointer. It hides for as long as the game has the headset. Play in VR, there or
  in the window, is the same `steam play --vr`: the engine sends it to the lobby that runs, with that lobby's picture quality
  (another chosen meanwhile makes the lobby anew once no game is in it). Fields cannot be typed into there. Tests and pictures use `headset_panel::stand_in`,
  never a real lobby. Pictures: `--only mac-headset` (what the headset gets) and `mac-b1268-settings-home-*`.
- **A game starts on one complete released set of engine files or not at all, and they never change under it** (obelisk-cli
  0.1.11, its `docs/CLI.md`, Keyboard layout): the exact digests of every file (the manifest's `generations`) proven on every path
  that lets a launch go on, and every other file a start needs looked at (there, a file, its size, can be run). One lock for the
  whole library (`<library>/Voile.locks/library.lock`, outside what an install replaces): every launch, Rosetta's too, holds it
  shared as one open file from before its runtime is picked to its game's exit, inherited by its supervisor; every change (patch,
  recovery, install, repair, removal) holds it alone from before its look to its last check. No pin, no launch. The lock is the fast
  path, never the proof: nothing is replaced, put back or removed before the session records and the processes running a file of the
  library's runtimes (`voile/live.rs`) show that nothing of its engine runs; a look that failed or is not whole is never "nothing". A
  release is laid only once every member of it is what its archive holds (type, size, mode, link, SHA-256), before its place and in
  it. Only APFS: a repair is one atomic exchange or is refused, with no other way to make it, and nothing is laid anew there either. A refusal is the CLI's `engine_files` error, which Home shows
  with **Repair**: never tell anyone to delete a file of it. What a guest writes goes to its log through the supervisor
  (`game_log.rs`), by a blocking pipe that is always read: nothing of logging may ever block, refuse or end the game. voile-lkd `bf0af9b` (the attach stop as link state, the
  event ring) is **held back**: one start of five on it got Easy Anti-Cheat's "Debugger detected" (2026-11-23 08:06); never ship it before that is explained. **Accepted limits** (the architect's rulings after the seventh
  verification, 2026-11-23: not to be reopened without new evidence): a supervisor suspended by a debugger or `SIGSTOP` stalls the
  game's standard error once the pipe fills (as in 0.1.8; it takes someone to stop it, and a drainer of its own would change the
  process tree around the game): no new process for it, and no stopped-reader test; an unrelated process that maps a file under the
  library makes a repair refuse (the refusal names the process and the path where it can); the host-side helpers' output
  (`metal-HUD:`, `wsd`) is outside the guest's byte cap, bounded by their own counters; a start by 0.1.10 or older knows no library
  lock: what it races is covered by the look at what runs, and by the one release's locks it knows, and no further. Home offers
  **Restart VRChat** only for a confirmed lost picture of its own running session, the one it names (`controller/picture.rs`, R1;
  one decision per session, shared with the bridge and the incident capture; confirmed only by evidence dated after the drop, ended
  only by a counter that grew, and once confirmed never by the first count of a new swapchain): never make a covered, locked or slow game look lost,
  nor one that could not be read. Benchmarks: `tools/mac-bench/session.sh` (the screen must be unlocked; only valid
  windows are scored).
- **The engine patch (obelisk-cli's files over Voile's) must replace every earlier build's files.** Each manifest entry lists
  the SHA-256 every earlier `cli-v*` put at that path (`previous`); `scripts/build-engine-patch.sh` (from 0.1.8 reading every `cli-v*` release on GitHub) writes none that leaves one
  out, and `every_earlier_release_s_files_are_replaced` (with `OBELISK_PRISTINE_RELEASE`) checks it from the real tags. A file
  of ours loaded in the game's process (Neptune's `d3d11.dll`/`dxgi.dll`, the Wine driver) is changed only when necessary and
  soaked over several starts first. Measure VRChat on a Mac with `tools/mac-bench/bench.py` (`docs/mac-performance.md`): one
  results file per start, the screen unlocked and the window in front, or the shown-frame numbers mean nothing.

## Whose game Home reads

Home and the private bridge share one start slot. Only Home's `steam play` puts a Home marker in that slot, when
the CLI names the running game. The slot keeps the boot, session UUID, launcher PID and birth time, and the chosen
profile. It holds no destination or account credentials. Restarting N4N0 does not change who started the game.

Home checks that marker against the current engine pointer, the running session record and the process macOS sees.
A missing marker, a reused PID, an unreadable record or a bridge start gives Home no game. A damaged current engine
record still appears on Home with **Set aside** under the usual start rules. Close checks again at confirmation and
before requesting a quit of that exact session. Restart after a lost picture also needs the original arguments,
which stay in memory only.

The personal log list lives in `controller/mac_game.rs`. It checks ownership before looking in the engine's folder
and again after selecting the files. Each file must have been created during this launch and repeat the launcher's
actual arguments, including its profile. Rotation keeps each matching file for History. The live watcher follows
the newest one. The account, Calls, gallery rosters, shared visits, world and video history all use that selection.
History keeps its existing computer-wide scope and byte offsets. The bridge's private host follows its own launch
link separately.

Typing a network address makes this Mac a companion. The local game's visits and videos can still enter History.
The live world, avatar, capture split and OSCQuery follow the selected OSC route. Clearing the address lets a running
Home game supply them again, even with camera sharing off.
