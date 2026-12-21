# Camera, video and 3D pictures on Apple silicon

Range `a455100bd..3611d63c1` and the fixes on `mac/b1221-camera`. This is a debug audit, **sandbox, not the headset/game**. No Steam, VRChat, account, installed engine modification, release or headset. **Works** covers the named implementation or test. **Hidden** means the UI excludes a capability. **Missing** means a component is absent. **Live?** marks behavior that still needs a real game or person. Paths below are in `crates/orbiters-desktop/src` unless a crate is named.

## Desktop camera

| Change | Mac now | Evidence and change | Still to check |
| --- | --- | --- | --- |
| Home's game, including starting N4N0 second | Live? | `controller/launcher/machine.rs::camera` uses the launch's actual host features, or the running session's shared directory after restart. `controller/mac_game.rs` looks up the OSCQuery port in that game's log. `vrchat_is_found_by_its_log_and_heard_on_the_loopback` uses a local fixture. | Restart N4N0 with the camera already open. Only a Home game with shared textures can supply frames. Check how long discovery takes. |
| A missed opening | Works | `service.rs::keep_orbit` runs `follow_worn_kit` on a two-second interval with a game. `camera_keeper_reads_a_missed_opening_from_the_camera_tree` checks recovery from a known closed state. | The interval excludes query time, launch discovery and finding the panel. No two-second live measurement. |
| A missed close | Works | `camera_keeper_reads_a_missed_close_from_the_camera_tree` and `camera_query_repairs_a_missed_close_but_never_a_newer_opening`. `CameraWatch` also checks the rim on screen. | Rapidly close and reopen in a world. |
| Pose before moving the camera | Works | `capture_ctl.rs::learn_camera_pose` reads `/usercamera/Pose` over OSCQuery. `camera_pose_is_read_from_the_tree_when_none_came`. | Shoot and scan without moving after a restart. |
| Upright tools in portrait and upside down | Works | `zones::camera_on_screen` places upright screen rectangles independently of camera roll. The rotating plane and counter-rotation in `vr/layout.rs` only apply in a headset. | Check detection if VRChat changes the desktop panel's aspect ratio. |
| Dismiss until reopening | Works | `bf9391856` adds a desktop Close button beside Links on Mac. `mac_camera_tools_fit_the_game_before_the_first_stream_frame` and `tools/mac-overlay/check.py --only camera`. | Check once with OSC off. |
| Both buttons say 3D | Works | `panels/camera_draw.rs` draws a 3D picture badge and the subject. `beside_the_desktop_camera_each_tool_does_its_work`. | Inspect both labels on the owner's screen. |
| First picture without a capture notice | Live? | The camera tiles use `Action::Picture` through the shared desktop capture route. The test `a_first_3d_picture_reaches_the_worker_on_fresh_settings` reached the mock worker without a notice. | Verify the actual first picture and restoration on a compatible avatar. |
| No N4N0 on the avatar | Works | `the_camera_says_when_the_avatar_has_no_kit_and_offers_its_two_ways`, `follow_worn_kit`, `CameraWatch`. Panel detection uses the game window. Demo and Add N4N0 stay available. | Switch avatars and check which tools need the kit. |
| OSC off under the camera | Works | `e5f8831bb` gives `OscOffWatch` a local start time for Home's game. `under_the_camera_tools_while_they_are_drawn_and_nowhere_else` and `standing_still_and_silent_with_osc_on_is_never_called_off`. | Check the quiet interval and a stationary avatar. |
| OSC off in the Quick Menu, page header and wheel | Works | `e5f8831bb`, `the_quick_menu_s_wing_says_it_when_nothing_else_does`, `an_open_sheet_s_head_says_it_and_the_wing_beside_it_does_not`, `the_wheel_says_it_in_one_short_line`. | Check a single notice at a time. |
| OSC off in the sidebar | Works | `e5f8831bb` supplies the state to `app.rs` Action Menu and its tooltip. | Check hover. |
| OSC off in Photos & captures | Works | `e5f8831bb`, `pages/capture.rs` uses the same `osc_off_of` verdict. | Check the capture status. |
| OSC returns under a new service name | Live? | `e5f8831bb` wakes the local service keeper, keeps port 9001 and differentiates announcements by generation. `mac_osc_return_restarts_only_the_home_game_service`. Explicit LAN selection wins. | Verify game rediscovery and avatar input with no app restart. |
| Mismatch buttons | Hidden | `Here::MAC.mismatch_buttons` is false. No overlap with camera tiles. | No Windows reporting button on Mac. |
| QR codes | Works | `a_code_found_beside_the_desktop_camera_opens_in_the_browser`. Same session-bound stream as recording. | Test a code, including opening the web link once. |
| Written links | Live? | `camera_links.rs::one_picture` reads the Mac stream, masks marks and converts BGRA. `read` uses PP-OCR on demand. | Try a sign, including first download and the picker. No OCR model downloaded here. |
| Held camera, hand transfer and shutter marks | Hidden | `vr/camera.rs` and `vr/mod.rs` need controllers and a headset. Desktop follows the visible window. | No tracked hands. |
| Follow VRChat's frame timing | Hidden | `pages/settings_registry.rs` gates the switch with SteamVR. The desktop has no tracked camera pose to correct. | None on desktop. |
| Advanced calibration and Line up | Hidden | `pages/settings.rs` only draws the card with SteamVR. `panels/settings_sheet.rs::cards` omits calibration on Mac. | None on desktop. |
| Calibration check and movement prompts | Hidden | Same card and panel gates. The moving prompt needs the VR overlay. | None on desktop. |
| 3D picture timings | Hidden | Same gates for the SteamVR renderer's diagnostics. | No VR timing data on Mac. |

## Recordings, editing and History

| Change | Mac now | Evidence and change | Still to check |
| --- | --- | --- | --- |
| Camera or first-person recording | Live? | `controller/video_rec/mac.rs`, `only_a_home_game_on_a_camera_engine_can_record`, `a_closed_camera_returns_only_our_changes_on_the_same_route_once`, `only_the_original_home_route_gets_its_camera_mode_back`. AVFoundation receives shared camera frames or the selected Mac window and optional panels. | Check one press from Photo, Stream and off, crop guide, mic and game audio, recording indicator and original mode on Stop. |
| Source timing, stalls and resize | Works | `shared_memory_stall_close_reopen_resize_and_disconnect` and `a_late_poll_holds_the_previous_picture_until_the_new_slot`. Timing comes from fresh frame arrival. | Verify sync in a long real recording. No exact source timestamps claimed. |
| Headset eye interruption and restoration | Hidden | Mac has neither SteamVR nor an eye reader. Window recording remains available. | None on desktop. |
| Trim on or between keyframes | Works | Every cut and crop encodes only the kept video and audio. Only a whole, uncropped, unrotated movie can use passthrough. If a previous edit left a video track longer than its presentation, the export encodes again. `stored_samples_are_only_the_kept_frames_even_without_edit_lists` checks the stored sample counts and times independently of playback. `exact_trim_sound_and_exclusive_publish` checks numbered frames and audio. | Encoding takes time and may slightly reduce quality. A future smart trim like the Windows path could copy intact groups of pictures (GOPs) and encode only the partial groups at the boundaries, keeping excluded samples out of the file. |
| Cancel an edit | Works | `bf522864c`, `cancelled_export_removes_partial` covers the final check even on a short copy. | Try cancelling a long save. |
| Front index for trims | Works | `mac_copy_between_keyframes_and_crop_are_progressive` checks the encoded MP4 for a leading movie index, H.264 and no fragments. | Test the intended upload destination separately. |
| Front index for crops | Works | `bf522864c` enables network optimization for the export writer. The same test inspects the crop including AAC. `rotated_mov_crop_matches_preview` covers rotation. | Verify the desired guide on a real clip. |
| Front index for finished recordings | Works | `41201ee48` leaves the capture writer fragmented for crash safety, then exports a checked, flat MP4 without re-encoding. `mac_published_recording_has_a_front_index` and `hardware_crop_clock_and_no_replace`. | Needs space for another copy during indexing. Check a long recording. |
| Recover complete fragments | Works | `41201ee48` uses the existing MP4 scanner. `interrupted_writer_keeps_complete_fragments` exits a child mid-write. `mac_recovery_saves_intact_prefix_once_without_overwriting` tears the last fragment and checks locks, age, filename conflicts and repeated scans. | A scan skips active and recently modified files for 30 seconds. An unreadable file stays in place. |
| Preview after a dark opening | Works | `5637b66dd`, `mac_poster_looks_past_black_frames` checks a bounded set of seeks. `a_video_from_elsewhere_is_listed_with_its_thumbnail_and_length` covers an obsolete cached poster and preserved notes. Listing reads headers for missing length. | An entirely dark clip keeps its first frame. |
| Open folder in the saved notice | Live? | `app.rs` calls `pages/editor/files.rs::reveal` with the video path. Finder gets `open -R`. | Press the notice and check selection. |
| Jump to Photos & captures | Live? | Same callback calls `request_focus_recorded_video`. | Check that the selected recording scrolls into view and highlights. |
| Play a recording in the window | Works | `fragmented_player_seek_step_and_eof`, `exact_trim_sound_and_exclusive_publish` including playback and tone after seeking. Desktop uses AVFoundation. | Check speakers, full screen and a long clip while the game runs. Windows Media Foundation hardware settings do not apply. |
| Play inside the VR Media page | Hidden | SteamVR-only viewer. The Mac window plays recordings. | No headset. |
| Videos played by a world in History | Works | `e5f8831bb` feeds plays from Home's followed log into the local history. `mac_video_history_follows_only_the_session_home_started` covers a room change, a restart and no Home game. | Check the Videos filter, titles and their timing. This follows the current session from its last join. It does not import unrelated logs or create visited-world records. |
| Hand player on the avatar | Missing | `hand_player::SUPPORTED` follows `orbiters_video::stream::SUPPORTED`, a Windows Media Foundation stream player. The tracked video surface also needs the VR renderer. No equivalent native Mac playback surface. | Requires a network player and a way to show its picture on that surface. Shared camera textures are read-only input. |
| Hand player quality, picture on Play, cache and nearby playback | Hidden | `pages/home/{views,youtube}.rs`, `pages/videos.rs`, `overlay/orbit/mod.rs` check support before exposing controls. | No hand player on Mac. |
| Hand player viewings in History | Hidden | The shared `Videos::viewed` logic receives no local hand player events here. | A world's own video is separate. |
| Lighting, hand tracking, occlusion and hiding under menus | Hidden | `pages/settings.rs` requires support and a headset. | No controller or headset overlays. |

## 3D pictures and reconstruction

| Change | Mac now | Evidence and change | Still to check |
| --- | --- | --- | --- |
| Capture, keyframes and paired depth | Works | Test camera, 60 frames at 640×360. `pattern.log`, `depthrules.log` and `kbench.log`. | Real avatar marks, faces and room depth. |
| Reconstruction speed-ups | Works | `orbiters-reconstruct` ran on Apple M3 Metal. `reconstruct.log`, `pause.log` and `resume.log` cover training, concurrent face detection and final output. `small_colour_steps_use_shorter_lists_without_changing_the_viewer` and `eight_pixel_tiles_render_the_same_image_and_gradients`. | No Mac release timing or comparison with the Windows percentages. |
| Packed bfloat16 optimizer state | Works | `small_moments_keep_tiny_variances_through_a_checkpoint`. Resume from iteration 10 reached 40. | Real large sessions remain unmeasured. |
| Shader changes, sorting and culling | Works | `every_kernel_translates_for_metal`, `a_viewer_sizes_its_sort_and_buffers_by_the_set_it_shows`, `culled_views_draw_what_whole_ones_do`, `a_viewers_draw_is_its_step_and_present_within_rounding`. `rasterdump960.log` exercised the 16×16 tile lab at 960×540. | No headset measurements. |
| Memory when paused | Works | `released_keyframes_give_their_memory_back_and_steps_go_on`. Worker reported pause acknowledged, device gone, checkpoint kept, then exited. A new process resumed. `controller/reconstruct_ctl.rs::check_pausing` has timeouts for a process that lingers. | No OS-wide memory or release benchmark. |
| Discrete GPU stall guard | Hidden | Requires local SteamVR activity and a discrete GPU. The ordinary pause and exit guard still runs. | No discrete GPU or headset. |
| Around me GPU budget, motion and adaptive quality | Hidden | SteamVR supplies the headset timing and movement. Desktop Metal rendering uses shared viewer kernels. | No headset budget on Mac. |

## Obelisk and evidence

| Change | Mac now | Evidence and change | Still to check |
| --- | --- | --- | --- |
| Obelisk host and stream camera | Works | No fork change. The CLI contract since 0.1.15 advertises `--shared-textures` and `--free-pointer`. The app uses the host folder of the Home launch, `orbiters-spout/src/mac.rs` for pixels, the engine window for the camera rim and the game's own OSCQuery for Mode and Pose. | Actual VRChat publishing, permission prompts and game audio. |

The tests ran in a Mac debug sandbox, not the headset/game. Local evidence is under `/Users/blackorbit/Orbiters-N4N0/target/mac-1221b/camera/` on the test Mac.

- `red.log`, `desktop-red.log`, `panel-red.log` record the original failures. `panel-after.log` has the three corresponding Mac desktop passes. `mac-camera.png` shows both 3D labels, QR code, Links and Close. The test lays out both sides and small, ordinary and Retina windows.
- `spout.log` records 11 passes from `tools/mac-spout/check.py` with a test sender on the engine's Direct3D path. Listing alone copied no frames. Reading started and stopped on demand. The sender closed and reopened at a different size. The reader waited for the requested name and disconnected when the sender left. No engine file changed.
- `baseline.log` covers capture (44 passed), reconstruction (252 passed, 13 ignored), Spout (11 passed) and the original video tests (46 passed, four ignored). `video2.log` covers all 50 active video tests with the fixes, including an actual child exit during a recording. `video-isolated.log` covers seven repeated tests in isolation.
- All 17 reconstruction examples ran on synthetic input. The first raster dump asked for a small view, which uses 8×8 tiles. The lab needs 16×16, so `rasterdump960.log` uses 960×540. The two legacy converters reject the current v2 file as expected. `compact_tree_v1.log` and `tree_v2_convert.log` use a synthetic v1 tree, and `dump.log` uses the actual v2 output. The posed view is its own reference for the off-path smoke test. These are execution checks, with no claims about real-world speed or quality. The detector used the repository model and the previous Mac build's ONNX Runtime beside a private debug worker.
- The native workspace check and Windows GNU desktop test check passed. The Git Bash cross-check `scripts/linux/check.sh mac` could not run here because Mac Bash rejects `pwd -W` and the stand-in is absent (`cross-mac.log`). Release GPU bench and overlay soak could not run in this debug-only, headset-free audit. No translations changed.
