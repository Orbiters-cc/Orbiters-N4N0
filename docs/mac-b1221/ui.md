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
