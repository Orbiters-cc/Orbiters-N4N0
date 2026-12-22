# The hand player on Apple silicon

## What Windows actually does at 407ca8983

The Windows desktop plays **in Orbiters’ window**. The VR renderer reads the game window for uncovered cards. Only the headset gets its tracked movie. There is no hand screen renderer in `overlay/orbit/desktop/` or `desk_shared.rs`.

* Home’s YouTube results and music page start a `hand_player::Session` with its window `View` (`pages/home/mod.rs`). Videos offers this for YouTube IDs only, via `hand-player:<id>\t<title>`. Desktop overlay buttons ask for that same page and say “Playing in Orbiters' window.” The handler in `app.rs` brings Home to the front. Home, Music and YouTube show the player, with pause, seeking, sound, quality and close. When VRChat is running, a missing or unread avatar, absent kit or kit without a player disables Play (`PlayerWhy::of_status`). Without VRChat, window playback is allowed. With a headset and compatible avatar these requests instead send Play to N4N0.
* A strict YouTube ID goes to yt-dlp with Deno. The entry points accept YouTube IDs only. The resolver shares lookups and keeps up to 200 answers beside the tools, with expiration checks. Overlay search can prepare two addresses using already installed tools. The still is fetched at Play. The default ceiling is 720 lines. A new quality opens paused alongside the current stream, normally 1.5 seconds ahead. It takes over with a picture ready. Media Foundation owns the audio clock and plays through the default Windows output (`audio_endpoint: None`). No sound goes through OSC or into VRChat. `report_player` polls even on other pages. After a decoded frame a single viewing token survives seeks, quality changes, retries and decoder reopens (`history_counts_one_view_across_seeks_and_decoder_reopens`).
* On a compatible avatar `Said` sends Play, changes in playback, a five-second refresh while playing, and Close through the service. In `orbiters-n4n0/src/{hand,player}.rs` these open `N4N0/Player/Open` and use the kit’s text channel to send mode, size, tag and QR, with repeat blocks for arrivals. The avatar owns HeldLeft, HeldRight, Crossed and Holder. Broadcast timing comes from the sync service. The avatar receives no video pixels.
* In VR, `hand_eyes` and `screen_watch` read the game window and compositor mirror. Quad5 identifies the local or broadcast tag and fits marks. Head and hand poses anchor the resulting plane. Menus, the dashboard and taking off the headset hide the picture. The stream clock and sound continue. `hand_anchor::opacity` reveals over 45 ms and gives an unverified anchor 320 ms then fades it over 155 ms. The controller, room and world transition cases require VR. See `cold_start_and_loss_of_both_sources_hide_the_picture` and `headset_round_trip_checks_the_current_menus_and_never_resurrects_a_finished_video`.
* Nearby following (`vr/hand_watch.rs`, 360 lines and 24 fps by default) and Light the room are headset functions. Lighting samples both the frame and the ring of room pixels, then sends a smoothed colour as PlayerOrder::Light. The kit needs Red, Green and Blue parameters. The runtime clears stale light after a second. Neither feature is produced by the Windows desktop player.

## Mac desktop design

On `mac/b1222-hand-player` (based on `6aac864be`, nightly .40) the Mac window player is enabled independently of VRChat. The single switch `hand_player::MAC_TRACKED_PICTURE` stays false for the game panel, avatar orders from the window and room lighting including its controls. An actual game session is needed to judge those together. No version was bumped.

Home’s YouTube results, Music and History → Videos use the same Play action as Windows desktop. On Mac the local media reader gets Music and Spotify metadata without YouTube IDs. Music therefore also accepts a pasted YouTube link with Play or Return. A track title alone never triggers a lookup. The overlay’s Results and History ask Home to show the video in the window. The Mac tooltip names the destination. With a locally launched game the avatar compatibility checks still apply. The Windows headset path, including remembered placement per avatar and the direct avatar screen action, still uses its existing poses. A Mac window has no corresponding controller pose.

1. The window owns the session. AVPlayer plays MP4 or HLS, with one clock and audio on the Mac’s current output. AVPlayerItemVideoOutput hands back a BGRA pixel buffer on the stream worker. Accelerate scales it and swaps channels for the same latest-frame mailbox the window reads on Windows. The second player for a quality change opens paused, seeks and waits for the hand-off. A new picture gets a new serial even across players.
2. The Mac resolver asks the player which formats to keep before caching the listing. It offers H.264 with AAC in MP4 or HLS. The quality picker and Auto use that same list. Home’s YouTube and Music rows and Videos use the same avatar checks, with the local game identified by Home’s launcher on Mac. Without a local game the window is the only destination. The existing session supplies the thumbnail, transport controls, sound, quality preference and one History viewing after the first frame.
3. With the game switch on, the panel reads a poster or the latest RGBA frame from the window. It has no second audio source. No video goes to the game, OSC, disk or a service snapshot through this channel. Like the other visible panels, the movie panel is included in the recorder’s window list.
4. ScreenCaptureKit reads the game window alone, even when the stream camera is off. The title bar is removed before the shared Quad5 detector reads the local or matching broadcast tag and four or more marks. The fit is scaled to the game’s Retina pixels. Accelerate projects the picture into one click-through panel, clipping at the game bounds and fitting other aspect ratios with black bars. The panel and recording badge together must pass `panel::uncovering`. Menus, a free pointer, loss of focus, an ended stream or a changed target hide the picture. Loss of the marks alone holds the last fit for 320 ms then fades over 155 ms. Reveal takes 45 ms. There is no input hook or event sent to the game.
5. Room lighting samples the movie and the surrounding pixels in the game window. With the lighting preference and avatar RGB support it issues the same light order as VR. The switch and strength follow the tracked picture switch. Adapting the picture’s tint and following friends remain headset features. Neither a shared-texture camera nor the desktop window supplies the headset poses used for nearby distance and automatic playback within four metres.

### What crosses the local socket

- The path uses Darwin’s private per-user temporary directory and the local launcher PID. Both sides check directory ownership, permissions and path length. The reader requires an owned socket with mode 0600. Changing permissions refuses to follow a substituted link. Only a stale owned socket with a refused connection and matching inode can be reclaimed. Closing removes the name only while it still refers to this socket.
- Both ends check the kernel’s peer UID and PID. They require the same service parent, the same executable for all three processes and the expected sibling role (`--window` or `--orbit-desktop`). The process identity is checked again after reading its arguments. The one-process exception is for tests and `--orbit-lab`.
- A strict 11-byte video ID and random 64-bit play identity precede the frames. A new play of the same video invalidates the old reader and camera fit. The identity travels through the local Play order and hand status. It stays out of the shared playback state.
- Connect and transfer are nonblocking. Each message has a 500 ms deadline including partial progress. The workers poll for cancellation and keep weak references between transfers. A 24-byte header bounds RGBA data to 1920 × 1080 before allocation. The reader rejects invalid timestamps and repeated or decreasing frame serials. Paused streams use an empty heartbeat. A lost connection clears the picture.

## Programs and data

The separate Mac pins in `crates/orbiters-desktop/player-tools-macos.json` name the universal yt-dlp 2026.12.12 executable and Apple silicon Deno 2.9.9 zip. Update those with `python3 scripts/player_tools.py --mac --write`. Windows retains its existing archive pins and filenames. The installer checks size and SHA-256 before staging the files and giving the programs execute permission.

The default location is `~/Library/Application Support/Orbiters/tools/`, with `yt-dlp/<version>/yt-dlp`, `deno/<version>/deno`, the resolver plugin, yt-dlp and Deno caches and `answers-avplayer-v1.json`. The latter keeps up to 200 recent video resolutions, distinct from search results. The quality choice lives beside the tools folder in `hand-player-quality.txt`. Remove my data removes these through the existing local data cleanup. An explicit `ORBITERS_PLAYER_TOOLS` override outside that folder belongs to the lab and is outside cleanup.

## Sandbox, not the game · 2026-12-21

All files below are in `/Users/blackorbit/Orbiters-N4N0/target/mac-1221b/hand-player/` on the Mac. This was a debug build.

- `video-before.log` records the original platform refusal. `loop3.log` records AVPlayer playing the generated H.264 file, then the progressive MP4 and an Apple HLS playlist served from loopback. The test pumps the main run loop for AVFoundation. It checks fitted pixels, timestamp, audio track, volume, pause, seek, rate, hidden frames and end of playback. The audio track is silent. The test does not check audible output or a remote HTTPS server.
- `helper-pins.log` records the two native executables reporting their versions. The published checksums and byte counts matched. The installer and Remove my data tests use temporary files. `desktop-before.log` shows the old Mac picker accepting unsupported offers and trying Windows pins.
- From the desktop debug binary run `--orbit-lab hand <out>`. The lab writes two silent movies in private storage, passes their listing to the window session, changes quality while playing, then opens a non-activating stand-in and reads its five printed marks through ScreenCaptureKit. It uses the actual socket sender and receiver in one process. It passes the selected tag directly, without a service, OSC, a remote thumbnail, a sign-in or an online video request.
- In `lab2.log` the switch from 360p to 180p went from 0.164 s to 1.664 s on the same timeline. The moving strip and colour bars were visible at 2.17 s. The panel ignored clicks and hid on cover. I inspected `marks.png`, `movie-window.png` and `hand-player.png`. The movie filled the tilted card, covering the tag and all five marks. Its transparent corners left the background clear. Another application obscured the area in the first attempt, so the lab captures only its own two windows by ID, checks their stacking order and combines the actual window screenshots using the positions reported by macOS. This does not establish how the game and panels appear together on the owner’s display.
- `desktop-lab-before.log` and the images under `before/` show the inert Play buttons on both overlay pages. The original no-keyboard-hook test also caught a directory inside the panel source folder. The lab now lives beside the other files, keeping that test intact. I checked the new `Results.png` and `VideoHistory.png` against those earlier shots. Both now show Copy link and Drop in world without a Play button. The desktop window controls and light settings remain hidden, so their appearance on a Mac still needs review.

### Checks on the branch

Elapsed times include waiting for Cargo’s shared build directory. These are check times only.

| Check | Result | Log |
|---|---|---|
| `cargo check --target x86_64-pc-windows-gnu -p orbiters-desktop --tests` | Passed in 7 min 25 s | `windows.log` |
| `cargo check --workspace --all-targets` on Apple silicon | Passed in 3 min 30 s | `workspace.log` |
| `cargo test -p orbiters-i18n` | 22 passed in 3 min 34 s after marking seven lab diagnostics as developer-only | `i18n-final.log` |
| `cargo test -p orbiters-video` | 50 passed, 4 ignored, separate AVPlayer test passed, 4 min 1 s | `video.log` |
| Desktop debug binary and stand-in | Built in 4 min 42 s, lab passed | `lab-build-2.log`, `lab2.log` |
| Desktop hand player, shared geometry, Mac panels, video pages, lighting, YouTube and History flows with six test threads | 135 passed, 1 ignored, 7 min 57 s | `desktop.log` |

The Windows Git Bash wrapper `scripts/linux/check.sh mac` could not run here. It uses `pwd -W` and an external Windows toolchain (`cross-mac.log`). The native Mac check above covered the workspace. No Windows runtime, real game, headset, release GPU tour, overlay soak or release performance measurement was run. No version or release was made.

## Mac debug window and stand-in · 2026-12-22

Sandbox, not the headset. Evidence lives in `/Users/blackorbit/.t3/worktrees/Orbiters-N4N0/t3-5cd96ca3-37a29895d2cc1abc/target/hand/`. All runs used private profiles and helper directories. No installed copy, owner profile or VRChat session was used.

### What played

- `normal.log`, `normal.png` and `install.log` cover Big Buck Bunny (`aqz-KE-bpKQ`). The first run downloaded the pinned native helpers and showed 720p after 16.527 s. I saw setup at 9%, 49%, 84% and 100% in French (`setup-{1,2,3,5}.png`). Switching to 360p took 1.466 s and continued from 1.86 to 3.36 s. The script sought to 120 s, paused, resumed, reduced volume, went back ten seconds and sought to 30 s. The two seeks showed in 156 and 160 ms.
- The 3 h 01 min video `lFcSrYw-ARY` played for over five uninterrupted minutes. The first attempt was obscured. On the repeat (`long2.log`, `long-5m.png`) the warm first picture took 741 ms, then all 31 ten-second reports showed playback. The last report showed position 309.55 s. Across 7,444 samples the absolute picture timestamp difference from AVPlayer’s clock was 31.4 ms at the 95th percentile and 40 ms maximum. Worst wall-clock drift was 79.4 ms. Mean process CPU was 2.0% of the machine, peak resident memory 261 MB, at 310 s 196 MB, five seconds after closing the player with the test window still open 143 MB. These are debug observations only. AVPlayer reported an audio track. I could not listen to the physical speakers or measure their latency.
- `live-fr.log` and `live-fr.png` show live stream `rFZHOHl-L8A`, first picture after 8.45 s at 720p with audio, the French live label and quality picker. I did not play a public video lacking H.264. The format selection test checks exclusion of unsupported profiles.
- `error-ja.png` shows Japanese setup failure with Try again. I forced this with an unusable private tools path. The offline click test checks retry in the existing session. Mute and slider volume survive replacement decoders. The History test covers a single viewing token across seeks and decoder replacement. I did not inspect a live account’s History or test an online recovery by clicking the failed download.
- `shots/{en,es,fr,ja,pt-BR}/` contains Home results, Music and Videos. The Results and VideoHistory overlay images in the evidence directory match the previous Mac lab’s shared Windows toolbar layout. Actual Windows screenshots were unavailable here. The Mac flow test exercises each overlay request and the Music test presses Play with invalid, blocked and allowed links. Public playback used the debug app’s isolated player view, separate from the page fixtures.
- The stand-in (`--orbit-lab hand <out>`, `lab-final.log`, `panel-final/hand-player.png`) changed quality, captured five marks and drew the colour bars on the tilted card. The movie covered the five marks and tag and left the outer corners clear. The stand-in uses one process. A separate test launches two sibling processes and checks acceptance and wrong-role rejection in both directions. An unrelated local client was refused.

In the last debug build `close.log` and `close.png` show a second 720p to 360p switch. Five seconds after dropping the player there were zero owners of the workers’ shared repaint callback and zero owners of the last decoded frame. The open test window still used 151 MB. I did not establish that all OS and GPU allocations were returned. The failed-install test window also closed on schedule with zero callback owners (`failure-final.log`).

The developer command `--hand-player-test <id> --seconds 335 --check-close --shot <path> --shot-at 311` samples picture timestamps, drops the player, then measures again after five seconds. The shot ends the play early. Use `--script --choose 360` without a shot for the seek and quality run. The app’s main window and GPU can retain resources after the player closes. No release memory budget was measured.

### Checks and evidence

Before-fix logs in the same folder include `window-before.log`, `desktop-before.log`, `mute-before.log`, `retry-before.log`, `music-before.log` and `path-before.log`. The latter reproduces default chmod following a substituted link. The initial retry fixture failed during texture cleanup. The corrected test reached the missing retry assertion before the button was added.

I also ran a separate replay regression against the original `read` function extracted from `6aac864be` after implementing the change. It accepted the stale play of the same video (`replay-before.log`). The branch test rejects it.

| Check | Result and time including waits | Log |
|---|---|---|
| Debug desktop binary | First build 5 min 37 s, last build 1 min 47 s | `build.log`, `build4.log` |
| Native `cargo check --workspace --all-targets` | Passed in 3 min 26 s, repeated in 52 s | `workspace.log`, `workspace-final.log` |
| `cargo check --target x86_64-pc-windows-gnu -p orbiters-desktop --tests` | Passed in 5 min 55 s, repeated in 41 s | `windows.log`, `windows-final.log` |
| `cargo test -p orbiters-i18n` | 22 passed in 1 min 39 s | `i18n-final.log` |
| `cargo test -p orbiters-video` | 53 passed, 4 ignored, separate AVPlayer MP4 and HLS test passed, 53 s | `video.log` |
| N4N0 hand orders | 3 passed in 52 s | `orders.log` |
| Desktop hand player, Mac panels, video pages, flows and source checks, six threads | 149 passed, one ignored, one known failure in 5 min 59 s. Focused repeat 92 passed, one ignored, same failure in 6 min 20 s | `desktop.log`, `desktop-final.log` |

The final focused run (`desktop-last.log`, six threads, 1 min 56 s including the build) passed 31 tests, including all 15 channel tests, the updated Music button and both overlay requests. The only desktop failure was `layers::no_file_reaches_above_its_layer` listing `vr_tool_uninstall.rs` alone. Both `unseen` checks passed. I tried `scripts/linux/check.sh mac` but the Windows wrapper failed at `pwd -W` on this Mac (`cross-mac.log`). The native Mac workspace check passed. I did not run Windows, VRChat, Unity, a headset, a release build, GPU tour or overlay soak.

## What a real session must check before enabling tracking

Use a private Mac build with `MAC_TRACKED_PICTURE` enabled, an actual Home launch through obelisk-cli, local OSC, Screen Recording and a stand-in account. Check at ordinary speed and at 17–38 fps.

- Start from the real Results and History panels. Verify the service’s two child processes, a fresh and repeated play of the same video, switching videos and restarting either child. No old picture, light or extra sound should survive Close. Confirm a single viewing in History, the default output by ear, mute and quality changes while paused and playing.
- Check an unread avatar, an avatar without the kit, an older kit and the current kit. Change avatars and worlds while playing. Verify open and close, the unshared local tag and a signed-in broadcast tag. Check movement, Retina resizing, full screen, a second display, a partly obscured card, losing all marks and reacquisition, with camera sharing both off and on. Check menus and the recording badge, focus changes and pointer pass-through. Review the film for lag or flashes.
- Check room light in a dim and a bright world, strength, a manual lamp taking precedence and extinction on pause and close. Check a friend receiving the broadcast. Automatic nearby viewing still lacks a reliable Mac distance source.
