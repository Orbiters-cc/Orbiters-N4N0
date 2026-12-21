# Mac interface pass, 0.3.15-nightly.14 → 0.3.17-nightly.25 (branch mac/b1221-ui)

What a person sees on a Mac of every surface new or changed since `a455100bd`, drawn by this Mac's debug build with the
screenshot harness (`orbiters-desktop --screenshot`, sandboxed settings, made-up people and worlds, no account, no game).
**Sandbox, not a real session**: no window was put on screen, no VRChat, no Notification Center, no menu bar item.

Words as in `docs/mac-b1213.md`: **Works** (drawn right on a Mac), **Hidden** (a capability keeps it away on a Mac, as it
should), **Missing** (should be there and is not), **Live?** (drawn right; needs a real session to call it done).

Pictures are under `/Users/blackorbit/Orbiters-N4N0/target/mac-1221b/ui/` (`U` below): `window/<lang>/` the window at
Retina 2x (1280 × 820 points), `panels-mac-normal/<lang>/` and `panels-mac-optimized/<lang>/` the panels around VRChat's
menus as a Mac has them (new scene set `--only orbit-mac`), `narrow-fr/w<points>/` narrow windows, `chat-bar-en/`,
`sharing-en/`, `player-en/`, `raw/look-en/` and `raw/orbit-en/` (panels as Windows draws them), `raw/en/` (first English
pass, 50 scenes).

## The window

| Surface | Mac | Picture | Changed | Left |
|---|---|---|---|---|
| Settings at the foot of the navigation | Works | `U/window/*/launcher-b1216-settings.png` | — | — |
| Discord on the version line | Works | same | — | — |
| Rank in the top bar, narrow windows | Works | `U/narrow-fr/w1000,w860,w760/launcher-points.png` | d6f693ae9: below 64 points a Mac leaves the world's name out instead of a lone "· …" (the traffic lights take the bar's left) | — |
| Automation in the navigation | Works | `U/window/*/b1216-automation-tab.png` | — | — |
| Explore groups progress | Works | `U/window/*/explore-groups-b1216-reading.png`, `-paused.png` | — | — |
| Public Avatars: Wear it, Undo, favourites, stars | Works; Live? (game closed path, VRChat API) | `U/window/*/public-avatars-*.png` | — | — |
| History: timeline, filters, search | Works | `U/window/*/history*.png` | — | — |
| What's new window | Works | `U/window/*/b1216-whats-new.png` | — | the notes themselves name the taskbar and Start menu (release text, not the app's) |
| Formatted notes in Settings › About | Works | `U/window/{en,fr,pt-BR}/b1216-about-notes.png` | 16c79adcb: the scene now opens App & updates (it showed Accounts) | — |
| A person's profile: instances together, the invite plane | Works | `U/window/*/launcher-b1217-together.png`, `-asked-rows.png` | — | — |
| The clock's grey count | Works | — (seen in the English pass, no scene of its own) | — | — |
| Share with friends | Works | `U/sharing-en/gallery-friends*.png` | 9aa77217c: "no friends yet" no longer offers VRCX/VRCX-0/VRCNext on a Mac | — |
| Desktop World view | Works | `U/window/*/b1219-world-detail.png` | — | — |
| Close all on Home | Hidden (`VR_HERE` false: the Headset/Tools row is Windows-only; `quit_everything` is Windows-only) | `U/window/*/b1219-home-close-cancel.png` | — | — |
| Empty friends card on Home | Works after fix | same | 9aa77217c: said "keep VRCX, VRCX-0 or VRCNext on this computer" on a Mac | — |
| Social list / a friend's instances when empty | Works after fix | — (text) | 9aa77217c | — |
| Unity projects Update / Update all | Works; Live? (Unity) | `U/window/*/projects-updating-all.png`, `U/raw/en/projects-update-all.png` | — | — |
| Desktop notification cards | Missing → Live? | `U/raw/en/b1222-desktop-notify.png` (Windows' card, not drawn on a Mac) | e2c5a0899: messages, boops, invites, invite requests, group photos and want-to-play go to Notification Center, quietly (the app's sound plays), a click opens their page | friend alerts stay as before (their own system notice, click opens the window only); the person's own sends are not posted. Needs the signed app: an unbundled program gets none |
| Linked VRChat account cards | Works | `U/window/*/b1220-settings-vrchat-link-report-armed.png`, `b1220-home-vrchat-linked.png` | — | — |
| Update button feedback | Works | `U/window/*/b1220-update-restarting.png` | — | — |
| Optimized / Normal / Best look (Settings › Overlay & VR) | Works | `U/panels-mac-optimized/*/`, `U/panels-mac-normal/*/` | — | it chooses the panels' look only; the window has none |
| Advanced calibration, VR-only groups in Settings | Hidden (no "In the headset" group on a Mac; overlay sheet rows behind `Facts::mac`) | `U/window/*/b1227-calibration-check.png`, `U/panels-mac-*/*/orbit-mac-settings.png` | — | — |
| Chat bar microphone, Listening / Thinking | Works | `U/window/*/home-listening.png`, `U/chat-bar-en/chat-thinking.png`, `bar-rest-*.png` | — | — |
| Photos & captures: video notice, highlighted new video, OSC line | Works | `U/window/*/b1220-video-saved-highlight.png`, `U/raw/en/b1227-osc-line-home.png` | — | — |
| Hand player controls and quality picker | Live? (drawn by the shared painter; whether a Mac offers Play on hand player was not looked at in a game) | `U/player-en/b1230-player-*.png` | — | — |
| Start with no splash screen | Live? (a real window; not opened, so as not to take the owner's screen) | — | — | — |
| N4N0 companion › Footprint | Missing (logic) | — (the scene feeds made-up rows) | — | `perf::scan_raw` is empty off Windows: on a Mac the card keeps "Measured every few seconds…" with no rows; Live's notes name Task Manager. For the performance delegate |
| Traffic lights, title drag, Cmd shortcuts, full screen, menu bar item | Live? (drawn traffic lights and ⌘K/⌘J chips right; behaviour needs a real window) | every window picture | — | — |

## The panels around VRChat's menus (a Mac's `Facts::mac`)

| Surface | Mac | Picture | Changed | Left |
|---|---|---|---|---|
| Quick Menu's side tiles | Works | `U/panels-mac-*/*/orbit-mac-qm-idle.png` | — | — |
| OSC-off line (wing, wheel, sheet head) | Works | `U/panels-mac-*/*/orbit-mac-qm-osc-off.png`, `-wheel-osc-off.png`, `-all-osc-off.png` | — | — |
| All tools | Works | `U/panels-mac-*/*/orbit-mac-all.png` | — | — |
| Settings sheet | Works after fix | `U/panels-mac-*/*/orbit-mac-settings.png`, `-settings-small.png` | b97cea9a4: the card was "Menus and headset" with a headset icon on a Mac; now "Around VRChat's menus" | pt-BR's Rendering line is cut with "…" (Windows too) |
| Optimized look in the panels | Works | `U/panels-mac-optimized/*/` | — | — |
| Social, Pictures sheets | Works | `U/panels-mac-*/*/orbit-mac-social.png`, `-pictures.png` | — | ja: the assistant's example phrases are English, and a lone "ボタンで" caption above the talk button (Windows too) |
| Mismatch buttons and their X | Hidden (`HERE.mismatch_buttons` false; their Settings switch too) | — | — | — |
| Close all / Quit everything | Hidden (`panels::quit_shown` is headset and Windows only) | — | — | — |
| Avatar state | Works (shared sheet) | `U/raw/orbit-en/` (Windows-shaped scenes) | — | not drawn with `Facts::mac` |

## Checks run

- `cargo build -p orbiters-desktop --bin orbiters-desktop` (debug), then the screenshot runs above.
- `cargo test -p orbiters-i18n`: 22 passed.
- Desktop tests `desktop_notify system_notice pages:: panels:: flows:: screenshot::` (6 threads): 939 passed, 2 failed,
  both in code this branch does not touch and not rerun at 3611d63c1:
  `pages::launcher::vr_start::tests::t4_the_tools_row_shows_switches_waiting_as_chosen_in_manifest_order` (a `C:\x\Face.exe`
  path read on a Mac) and `overlay::orbit::flows::play_on_hand_player_in_vr_never_falls_back_to_desktop_window`.
  New tests: `desktop_notify::tests::a_mac_gives_notification_center_what_came_from_others_once`,
  `pages::launcher::row::tests::the_empty_friends_card_names_only_programs_this_computer_can_have`.
- `cargo check --target x86_64-pc-windows-gnu -p orbiters-desktop --tests`, `cargo check --workspace --all-targets`: pass.

## Second pass (branch mac/b1221-ui2)

Drawn at this branch's head by the debug build (`--screenshot`, sandboxed, made-up data; **sandbox, not a real session**).
Pictures under `/Users/blackorbit/Orbiters-N4N0/target/mac-1221b/ui2/` (`V` below), one folder a language; the panels at
1280 × 720, the window at Retina 2x. Logs in `V/logs/`.

| Item | Was | Now | Picture | Commit | Reaches Windows |
|---|---|---|---|---|---|
| 1. Japanese, Social | example phrases in English (`tr_latin`, meant for VRChat's own panel); a lone 「ボタンで」 over the talk button: the line was pieces joined with " · " | the phrases translated; each case of the line one catalog sentence with `{word}` (ja 「ボタンを押して話します」, 「ハンズフリー。「N4N0」と言うこともできます」) | `V/1-social-ja/<lang>/orbit-mac-social.png`, `-wake-word`, `-hands-free`, `-hands-free-wake-word` | 4934dbad9 | yes: the same sentences (English "Talk by pressing the button" for "By the button"), the phrases in Japanese |
| 2. pt-BR, panels' Settings, Rendering | its line cut with "…" | a line that does not fit after its name goes whole under it, wrapped; the row grows (Spanish's Page size too); the language stepper shrinks to 15 before cutting (es lost "(English)") | `V/2-settings-ptbr/<lang>/orbit-mac-settings.png`, `-small.png` | c6ee4f670 | yes, the headset Settings sheet's same rows |
| 3. Home's Close on a Mac | compared with Windows' Close all (same `quit_row`): same place at the end of the row's line, same round button, Close in the button's spot on the second press, Cancel (×) beside, centred on the line; its label said "Quit everything" in every state, also while closing | label "Close VRChat", "Press to cancel" while that works, "Closing VRChat…"; look and behaviour unchanged | `V/3-home-close/<lang>/mac-ui2-home-close-{idle,confirm,starting,closing}.png` | 6d53dfce1 | no |
| 4. Sweep: OSC-off line (wing, wheel, All tools' head, sidebar row and its tip, Photos & captures' row), camera tools' Close, "Recording ended early" and the highlighted video, Mac wording for VRCX | right, except Photos & captures' Capture bar: a Mac's "VRChat's camera comes to a Mac…" cut after its first clause in every language | the bar's line takes a second row | `V/4-sweep/{en,fr,ja}/` (`b1227-osc-line-home*.png`, `capture-b1227-osc-line.png`, `orbit-mac-*osc-off.png`, `orbit-desk-camera-mac-ui2*.png`, `mac-ui2-video-ended-early.png`, `b1220-video-saved-highlight.png`, `gallery-friends.png`) | a9800dd11 | yes: a long line in that bar shows on two rows |
| 5. Scenes | — | appended at the end: `mac-ui2-home-close-*`, `mac-ui2-video-ended-early`; after `--only orbit-mac`'s others: `orbit-mac-social-wake-word`, `-hands-free`, `-hands-free-wake-word`, `orbit-desk-camera-mac-ui2`, `-osc-off` | — | 6d53dfce1, a9800dd11 | — |

Still wrong, not changed here:
- Japanese everywhere (window and panels): kana and kanji sit higher than Latin letters on the same line (「VRChatをプレイ」,
  「閉じる」 above its icon, All tools' OSC-off head touching the bar's top). The fallback font's metrics; seen at 407ca8983 too
  (`U/window/ja/`). Needs its own change in `orbiters-ui` fonts.
- The sidebar's "VRChat" row on a Mac is the local-network link (`pages::network::sidebar_status`): in the sandbox it says
  "OSC off" beside "Action Menu · OSC ready · 9001". In a real session Home's game should show it connected (**Live?**).
- Home with the game Home started: the Play card says "Quit the VRChat running now first" and the Close button sits alone on
  its line (Windows has the headset row there). Neither closing nor starting has a look of its own, on either system (only
  the label changes).
- Not drawn: the empty Social list and a friend's empty instances (the 9aa77217c wording) have no scene.

Checks: `cargo test -p orbiters-i18n` (22 passed); desktop `panels:: pages:: flows::` at 6 threads, 933 passed, 0 failed;
new tests `panels::tests::the_talk_line_is_one_whole_sentence_in_every_language` and
`settings_sheet::tests::a_short_line_too_long_for_its_name_s_line_gets_rows_of_its_own`, both failing on the old code
(`V/logs/red-before-fix.log`); `cargo check --workspace --all-targets`, `cargo check --target x86_64-pc-windows-gnu -p
orbiters-desktop --tests`: pass.

## The camera's column (branch mac/b1221-column)

Drawn by this Mac's debug build (`--screenshot <folder> --only orbit-mac`, scenes `orbit-desk-camera-mac-column-*` appended
at the end; **sandbox, not a real session**). Pictures under `/Users/blackorbit/Orbiters-N4N0/target/mac-1221b/camera-column/`
(`C` below), `before/` and `after/`, `en` and `fr`; logs in `C/logs/`.

| Item | Was | Now | Picture | Commit | Reaches Windows |
|---|---|---|---|---|---|
| The camera's column beside VRChat's camera panel | its top above the panel's: 181 against 185 at 1280 × 720, 271 against 277.5 at 1920 × 1080 (the Mac's fit kept the Links tile above the words' line under VRChat's buttons, though since batch 1215 the words start past that tile). On a Retina game window (2940 × 1912) the column is sized by the framing picker's room and was level already | level with the panel at all three sizes; the Links tile beside the words, nothing on them; the column ends above the words only where the window pushes them back under it (narrow window, column right of the panel) | `C/{before,after}/{en,fr}/orbit-desk-camera-mac-column-{720,1080,retina}-{idle,words,links}.png` | 6cf924cc0 (scenes 1113dd15d) | no: the change is in the Mac branch of `zones::camera_on_screen` |

Checks: `zones::` and `desktop_mac::` tests and the Mac camera tests (508 passed, 0 failed, `C/logs/green.log`), the
formerly failing `on_the_desktop_the_camera_s_column_is_left_of_its_panel_and_clear_of_vrchat_s_parts` among them; new
`on_a_mac_the_camera_s_column_is_level_with_its_panel_and_never_on_the_words`, failing on the old placement
(`C/logs/red-before-fix.log`); `tools/mac-overlay/check.py --only camera` over the engine's real window server, all
passed (`C/logs/check-py-camera.log`, `C/check-py/camera.png`); `cargo check --workspace --all-targets`, `cargo check
--target x86_64-pc-windows-gnu -p orbiters-desktop --tests`: pass.
