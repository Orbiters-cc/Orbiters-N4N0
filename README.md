# Orbiters - N4N0

> N4N0 has largely been developed with the help of LLMs (Claude Code, Codex, Gemini).

**One goal: remove the friction around playing VRChat.**

Free companion app for [VRChat](https://hello.vrchat.com/) on Windows and Apple silicon Macs: launcher, Unity project manager, and in-game VR/desktop overlay. It connects only through interfaces VRChat and SteamVR expose to other programs: no code injection, no reading of VRChat's memory, no change to its files.

![Orbiters - N4N0 Home: destination picker, Play in VR and Desktop, VRChat profiles, profile card, and friends list](docs/readme/home.webp)

<sub>All screenshots in this README are rendered by the app's screenshot harness with made-up people, worlds, projects, and accounts. Full presentation: [orbiters.cc/n4n0](https://orbiters.cc/n4n0).</sub>

## Download

Download `OrbitersSetup-<version>.exe` from the [latest release](https://github.com/Orbiters-cc/Orbiters-N4N0/releases/latest) and run it. It installs for the current Windows user in `%LOCALAPPDATA%\Programs\Orbiters - N4N0` without administrator rights, registers in Windows Settings › Apps, and offers optional desktop shortcut, start with Windows (tray), and start with SteamVR toggles.

The installer is not Authenticode code-signed yet, so Windows SmartScreen may show a warning (*More info* › *Run anyway*). Update integrity details are in [Releases and signing](#releases-and-signing).

Two update channels are selectable in **Settings › App & updates**: **Stable** (`X.Y.Z`, marked *Latest*) and **Nightly** (`X.Y.Z-nightly.N`, pre-releases). Features not yet in Stable `0.3.17` are marked **Nightly** below.

---

## Launcher

### Home, destinations, profiles, and startup tools

Pick a home world, incoming invite, live event, or previous instance in **Where**, then start VRChat directly into that instance with **Play in VR** or **Play in Desktop** through Steam.

- **Multiple VRChat profiles**: switch `--profile` slots right under Play; link your VRChat accounts to your Orbiters account in Settings › Accounts.
- **Favourite headset & startup tools**: pick a preferred SteamVR headset when multiple are installed, and toggle apps that start alongside VRChat (such as VRCFaceTracking, VRCVideoCacher, or custom shortcuts) with per-mode launch and auto-close rules.
- **Close all**: stop VRChat, SteamVR, and Virtual Desktop together with confirmation.
- **Other VRChat tools**: read friends and import history from [VRCX](https://github.com/vrcx-team/VRCX) (and its forks), VRCX-0, VRCX-0-Nanashi (**Nightly**), and VRCNext without duplicate counts, and optionally keep their databases up to date while those tools are closed (off by default; backs up before writing).

### Social and friend profiles

<table>
  <tr>
    <td width="50%"><img src="docs/readme/social.webp" alt="Social: one conversation per friend with boops, invite requests, instances, and friends list"></td>
    <td width="50%"><img src="docs/readme/person.webp" alt="Friend profile window: current world, invite request, emoji boops, and shared instances together"></td>
  </tr>
</table>

- **Friends list**: grouped by VRChat favourite lists with boops and invite requests at the top; service accounts separated at the bottom; optional VRChat sign-in (including QR code sign-in via the VRChat mobile app).
- **Social**: one timeline per friend combining boops, invites, and messages, plus **Instances** and **Together** tabs and desktop corner notifications while playing.
- **Person & World views**: current instance with Join / Select / Request invite, emoji boops, shared instance history, and 7-day × 24-hour activity heatmaps with common presence. Clicking a friend's world opens a dedicated desktop World view.

### Groups and 3D group explorer

<table>
  <tr>
    <td width="50%"><img src="docs/readme/groups-3d.webp" alt="Explore groups in 3D: interactive 3D graph of groups shared across friends"></td>
    <td width="50%"><img src="docs/readme/group-page.webp" alt="VRChat group page: Look, Members, Roles, Posts, and Events tabs"></td>
  </tr>
</table>

- **Group management**: view members, roles, posts, announcements (with group-photo invite-me notices), events, and nameplate banner previews.
- **Explore groups**: interactive 2D or 3D graph of every group your friends belong to, clustered by shared friends or weighted by time spent. Read slowly from VRChat and kept strictly on your computer.

### Events and History

<table>
  <tr>
    <td width="50%"><img src="docs/readme/events.webp" alt="Events: live event details, Join in VRChat, Invite me, and scheduled program"></td>
    <td width="50%"><img src="docs/readme/history.webp" alt="History: visited worlds and videos grouped by day with Select for launch"></td>
  </tr>
</table>

- **Events**: Orbiters events, your VRChat groups' calendars, and followed events with a **Can join now** filter, live group instances, and an event creator with VRChat and Discord previews.
- **History**: unified day-by-day timeline of visited worlds, stay durations, photos taken, and world video-player history: searchable, bookmarkable, and selectable for launch, with local SQLite backups in Settings.
- **Public Avatars**: browse featured and favourite public avatars with platform/rank/impostor filters, manage VRChat avatar favourite lists, and equip immediately or for your next launch ([docs/public-avatars.md](docs/public-avatars.md)).

---

## Unity projects

Works directly with the VRChat Creator Companion and ALCOM project list without either running ([docs/unity-projects.md](docs/unity-projects.md)).

![Unity projects list and selected project detail with Unity version, disk size, avatars, and Add N4N0](docs/readme/projects.webp)

<table>
  <tr>
    <td width="50%"><img src="docs/readme/projects-new.webp" alt="New Unity project dialog: create from VRChat Avatar, World, or custom templates, or duplicate a project"></td>
    <td width="50%"><img src="docs/readme/projects-packages.webp" alt="Project packages: VPM version pickers, Keep up to date switch, Restore, and Add Mixer"></td>
  </tr>
</table>

- **Create & duplicate**: start from VRChat Avatar, World, or custom templates, or duplicate an existing project as an independent copy with exact package versions after checking free disk space.
- **Packages & repositories**: manage VPM packages and repositories, run one-click **Update** / **Update all**, or enable **Keep up to date** to auto-update closed projects (leaving major upgrades and the VRChat SDK to you, and rolling back failed updates). Install [Mixer](https://github.com/Orbiters-cc/Mixer), N4N0, or the capture kit directly onto projects and avatars, and inspect Unity 6 SDK beta trials.

### Avatar thumbnail studio and avatar states

<table>
  <tr>
    <td width="50%"><img src="docs/readme/projects-studio.webp" alt="Avatar thumbnail studio: live preview on VRChat card, framing controls, and lens-shaped depth of field"></td>
    <td width="50%"><img src="docs/readme/avatar-state.webp" alt="Avatar state: Keep my pose across avatar switches and saved parameter states per avatar"></td>
  </tr>
</table>

- **Avatar thumbnail studio**: compose thumbnails directly on VRChat's card with live framing, poses, lights, backgrounds, expressions, bloom, halftone, ambient occlusion, point focus, and lens-shaped depth of field; export front/back/side reference sheets as PNG or upload straight to VRChat.
- **Avatar state**: save and restore avatar parameter presets per avatar, and keep sitting/lying poses across avatar switches with GoGo Loco, WetCat's Locomotion, or Nirvash's Lay/Sitting.

---

## In game

### Menus beside VRChat, All tools, and N4N0

<table>
  <tr>
    <td width="50%"><img src="docs/readme/overlay-all-tools.webp" alt="All tools sheet in VR showing Worlds in 3D, YouTube, Instances, Now playing, Media, Social, and tool tiles"></td>
    <td width="50%"><img src="docs/readme/overlay-n4n0.webp" alt="Talking to N4N0 in the VR overlay beside online friends"></td>
  </tr>
</table>

- **Docked menus**: colourful tiles dock beside VRChat's Quick Menu and around the Action Menu wheel in both VR and desktop mode (resizable down to 60%, hideable independently per menu, with optional **Fire**, **Dust**, or **Dissolve** closing effects in VR).
- **N4N0 companion & wrist menu**: optional avatar prop with a world-readable text panel and wrist watch button (no controller button is bound by default; customizable in SteamVR bindings). Speech is transcribed locally on CPU (NVIDIA Parakeet via sherpa-onnx). "Who is online" and "where am I" are answered locally; the optional assistant runs on Orbiters with a free daily quota and can be turned off while keeping everything else.
- **SteamVR dashboard**: the desktop Home view is also available as a SteamVR dashboard tab.

### Camera tools, video recording, and live translation

<table>
  <tr>
    <td width="50%"><img src="docs/readme/overlay-camera.webp" alt="Round camera tools above VRChat's camera in VR: 3D World/People picture, timer, duration, Video, 1st person, QR code, Links, Reposition, Translate, Framing"></td>
    <td width="50%"><img src="docs/readme/overlay-framing.webp" alt="Camera framing guides over VRChat's viewfinder with Crop video to guide"></td>
  </tr>
</table>

- **Round camera tools**: float above VRChat's camera, follow when grabbed or passed between hands, and align via **Reposition** (using N4N0's avatar marks) or manual **Line up**.
- **Video recording (no OBS)**: one press records VRChat's camera (auto-toggling Spout Stream) or 1st-person view as GPU-encoded MP4 up to 120 fps, isolating VRChat's audio (Windows 11 process loopback) plus optional microphone. Framing guides (`1:1`, `4:5`, `9:16`, `1.91:1`, `16:9`, broadcast/film) can crop the saved video automatically.
- **3D pictures**: **3D World picture**, **3D People picture** (flies around detected people and maps unseen angles), and **Manual 3D pic** with 0–10 s lens-side countdown and 1 / 4 / 8 s durations (requires N4N0's capture kit on the worn avatar).
- **QR codes & written links**: scan QR codes or read written links (`discord.gg/…`, `vrc.group/…`, URLs) through the camera and open chosen pages above the camera in VR or in your desktop browser.

<p align="center"><img src="docs/readme/translate.webp" width="660" alt="Held screen live translation in VR replacing Japanese signs, chat, and a poster with English"></p>

- **Live translation** (off by default): translates signs, menus, and chat in VR (in the world or inside a movable **Held screen**) and in desktop mode, plus one-press camera translation. Choose a local AI server (LM Studio, Ollama, llama.cpp), a server on your LAN, or Orbiters ([docs/translate.md](docs/translate.md)).

### VR settings, fast walk, hand player, and Worlds in 3D

<table>
  <tr>
    <td width="50%"><img src="docs/readme/overlay-vr-settings.webp" alt="VR settings in headset: tracker calibration, Keep them lined up, Smooth tracking, and Space drag and turn"></td>
    <td width="50%"><img src="docs/readme/overlay-closing.webp" alt="VR menu closing effects: None, Fire, Dust, and Dissolve with custom colour"></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/readme/hand-player.webp" alt="YouTube search inside the hand player alongside a playing video"></td>
    <td width="50%"><img src="docs/readme/overlay-worlds-3d.webp" alt="Worlds in 3D in VR: browse 3D world captures with FPS ratings, likes, labels, and view controls"></td>
  </tr>
</table>

- **Play space & trackers**: **Space drag and turn** moves and rotates your VR play space without altering SteamVR room setup; **Shake each tracker** calibrates mixed tracking systems; **Keep them lined up** corrects continuous drift with a headset tracker and recovers sudden jumps with Undo ([docs/vr-space.md](docs/vr-space.md)).
- **Fast walk & smoothing**: **Fast walk** adds up to +8 m/s in VR and stops in place when toggled off; **Smooth tracking** eases headset, controller, and tracker poses independently (via the app's SteamVR driver).
- **FPS booster & VR audio**: one-slider booster (*Off · Background · Picture · Avatars*) keeps changes only when measured frames rise and puts everything back on exit ([docs/fps-booster.md](docs/fps-booster.md)); automatic Windows default audio switching while SteamVR runs.
- **Hand player & YouTube**: search YouTube without an account or API key, copy links, drop cards, or play directly on N4N0's hand screen with timeline, volume, quality picker, optional room lighting, and ambient light matching. Includes one-click VRCVideoCacher setup for fixing world video players.
- **Worlds in 3D**: search VRChat worlds with public 3D captures, filter by **Not visited yet**, inspect captures around you or tabletop in VR, and Join / Create instance / Invite me.
- **Computer screen in VR (Nightly)**: second button beside the wrist watch brings a monitor or single window into VR (private to you) with laser click/right-click/scroll, resize, curve, on-hand pinning, and an on-screen keyboard.
- **QR codes in view (Nightly)**: optional setting marks QR codes visible anywhere in VR with their destination; point and pull trigger to open.

---

## Photos & captures

<table>
  <tr>
    <td width="50%"><img src="docs/readme/photos-viewer.webp" alt="Photos & captures with multi-layer VRChat photo viewer toggling Environment, Player, and UI layers"></td>
    <td width="50%"><img src="docs/readme/photo-editor.webp" alt="Non-destructive photo editor with layer stack and white balance / colour controls"></td>
  </tr>
</table>

- **Gallery & multi-layer viewer**: organizes VRChat pictures (including multi-layer Environment / Player / UI toggles), recorded videos, and 3D captures by world and instance, with adjustable card sizes and fast non-destructive MP4 trimming and cropping.
- **Photo editor**: layer-based adjustments (light, colour, curves, vignette, chromatic aberration, Gaussian/directional/lens blur, comic, **Ink bleed**, **Pencil**, text, crop). Originals are never overwritten ([docs/photo-editor.md](docs/photo-editor.md)).
- **3D captures & Edit in 3D**: reconstructs Gaussian splats locally on your GPU (`orbiters-reconstruct`) with an early preview that sharpens in place and optional idle refinement. **Edit in 3D** adds up to 8 colour lamps with shadows and optional lens flare plus lens-shaped depth blur. Export as SPZ, GLB, or PLY ([docs/splat-exports.md](docs/splat-exports.md)), send to Unity via [Mixer](https://github.com/Orbiters-cc/Mixer), or keep private / share with friends / publish to Worlds in 3D.
- **Free space**: clears VRChat caches and temporary data from a checklist showing sizes.

---

## Automation

Auto-accept invite rules and friend alerts are available in Stable `0.3.17`. Visual flows, VRCNext migration, and OSC routes are in **Nightly**.

![Automation flows list: friend online alerts, conditional auto-invites, schedules, and toggle switches](docs/readme/automation-flows.webp)

<table>
  <tr>
    <td width="50%"><img src="docs/readme/automation-editor.webp" alt="Automation flow editor showing When/Only if/Do blocks and Try it now"></td>
    <td width="50%"><img src="docs/readme/automation-osc.webp" alt="OSC routes tab: MIDI, sACN, Art-Net, and TCP routing with live value mapping and OSCRouter import"></td>
  </tr>
</table>

- **Visual flows (Nightly)**: combine triggers (friend online/status/world/invite request, entering a world, joins/leaves, your status, schedule/date, or manual Run), conditions (*Only if*, *Or if*, *Otherwise*, custom switches, cooldowns, *Wait* / *Wait until*), and actions (VR notice, sound, status/bio/home world, invites with confirmation, Discord post, avatar/state/parameter, media). Includes **Try it now**, run logs, and undo on delete.
- **VRCNext tab (Nightly)**: lists N4N0 and VRCNext flows side by side and moves compatible flows whole between apps so nothing runs twice, with backup and undo.
- **OSC routes (Nightly)**: route and remap values between OSC, TCP, MIDI, Art-Net, and sACN with live inspection, loop protection, port-conflict detection, and OSCRouter file import.

---

## Appearance and languages

<table>
  <tr>
    <td width="50%"><img src="docs/readme/appearance-settings.webp" alt="Settings Appearance: eight colour palettes, accent swatches, custom colour bar, and surface tints"></td>
    <td width="50%"><img src="docs/readme/appearance-aurora.webp" alt="Home screen styled in the Aurora colour palette"></td>
  </tr>
</table>

- **Themes & backgrounds**: 8 colour palettes, custom accent colours, surface tints, fonts, animated patterns, or any picture, video, or 3D capture as background with colour filter and blur. In VR, choose **Optimized** (lower resource use) or **Best look** (frosted glass and animated background).
- **10 languages**: English, Japanese, French, Spanish, Brazilian Portuguese, Korean, Polish, Simplified Chinese, Russian, and German, plus optional *English (furry)*.

---

## Reference

### System requirements

| Requirement | Details |
|---|---|
| System | Windows 10 or 11, 64-bit. Isolating VRChat's audio in recordings (process loopback) requires Windows 11. |
| VRChat | Steam version on the same computer for camera, log, and overlay features. |
| SteamVR | Optional. Required for headset overlays, fast walk, tracking smoothing, play space tools, and VR live translation. |
| Accounts | None required. An Orbiters account adds sharing, events, explorer points, and N4N0's optional assistant. |
| Disk | ~210 MB installed (~90 MB installer). Optional speech (~490 MB), text-reading (~50 MB), and local translation models download only when enabled. |
| macOS | Apple silicon `.dmg` pre-releases: see [On a Mac](#on-a-mac). |

### Stable and Nightly

- **Stable** (`X.Y.Z`, marked *Latest*) is promoted from a Nightly commit after testing.
- **Nightly** (`X.Y.Z-nightly.N`, pre-releases) ships frequently with per-release notes. On Windows, downloaded updates install cleanly on quit; **Settings › About › What's new** displays formatted release notes.
- **Currently Nightly only (0.3.18-nightly)**: Computer screen in VR, QR codes in view, Automation visual flows, VRCNext flow tab, OSC/MIDI/Art-Net/sACN/TCP routes, VRCX-0-Nanashi database support, and *Smoother pages on the hand*.

### On a Mac

Apple silicon builds (`.dmg`) run Unity projects, Photos & captures, 3D reconstruction and editing, Events, History, Automation, and OSC with VRChat on another device of the network. Home's **Play** can also launch VRChat locally in desktop mode (one instance at a time, with camera sharing, video recording, and overlay panels) via `obelisk-cli` 0.1.16+ downloaded from the separate GPL-3.0 [Orbiters-cc/Obelisk](https://github.com/Orbiters-cc/Obelisk) fork; none of its code is in N4N0 ([docs/mac-obelisk.md](docs/mac-obelisk.md)).

### How it works with VRChat, and what it does not do

Orbiters - N4N0 interacts with VRChat strictly through public VRChat, SteamVR, and OS interfaces:

| Interface | Used for |
|---|---|
| [OSC and OSCQuery](https://docs.vrchat.com/docs/osc-overview) | Avatar parameters (N4N0, saved states, capture kit, OSC routes), toggling VRChat's camera Stream mode while recording. |
| VRChat log files (`output_log_*.txt`) | Read only: current world and instance, joins/leaves, worn avatar, videos played. |
| Spout (VRChat's Spout Stream camera) | Camera image for videos, 3D pictures, QR codes, and written links; requires no VRChat login. |
| Steam | Starts VRChat via `steam -applaunch 438100` with documented launch options so Easy Anti-Cheat starts normally. |
| SteamVR (OpenVR) | Overlays, controller actions, compositor eye image (camera tools, translation, QR codes, and a few rows of it for the colour of the light on your avatar), `supersampleScale` (FPS booster), play space preview offsets. |
| SteamVR driver (`driver_orbiters_smooth.dll`) | Loaded by SteamVR into its own server for tracking smoothing, fast walk, and tracker calibration. Does nothing while disabled; never touches VRChat. |
| Windows Graphics Capture | Desktop mode only: small regions of VRChat's window to locate open menus/camera, or full game window during video recording. |
| Low-level mouse hook | Desktop mode only, while Left Alt is held with VRChat's wheel open, so the mouse can pick tiles on the outer ring. |
| VRChat web API | Optional VRChat sign-in only (per account, using your own session): friends, profiles, invites, boops, groups, instances, avatar equipping/favourites. |

What it does **not** do:

- No injection into VRChat, no reading or writing of VRChat's memory, no handle opened on VRChat's process, nothing touching Easy Anti-Cheat, and no modification of VRChat's files.
- The FPS booster never alters VRChat's priority or settings; it adjusts other background apps (Windows efficiency mode) and SteamVR's supersampling, journals every change before applying it, and restores everything even after a crash.
- It never requires your VRChat password. With optional VRChat sign-in, credentials go only to VRChat.
- **VRChat bridge** (not open generally): a private add-on for enabled accounts outside this repository. For all other accounts, Settings shows nothing and nothing listens ([docs/addon.md](docs/addon.md)).

### Privacy and network use

**Microphone and picture in SteamVR.** From SteamVR's start until VRChat has you in a world, N4N0 shows the avatar you selected on you (Windows; on unless you turn it off in Settings › Overlay & VR, or in the headset's VR settings; never while another game has the headset). Only while a mirror shows it, your microphone moves its mouth; if yours stays silent, N4N0 tries your other microphones. It is let go of as the mirror or the avatar goes, and has a switch of its own there and in Settings › Privacy. The avatar takes the colour of its light from a few rows of pixels of SteamVR's picture, looked at every two seconds at most. Both stay in memory: nothing is recorded or sent.

**Stays on your computer**: recordings and GPU 3D reconstructions, VRChat's log files (what is read from them and sent is in the table: a code of your world, codes of your friends), local speech transcription (NVIDIA Parakeet via sherpa-onnx), friends/history read from VRCX/VRCX-0/VRCNext, Explore groups graph cache, History SQLite backups, unshared photos and captures, Unity projects, and optional local VR motion logs (`logs\flight`, off by default).

**Codes.** Where the table says "code", N4N0 sends a hash (SHA-256) instead of the readable text. Orbiters hashes the codes of world sharing (world, instance, VRChat account) and of your friends in messages and calls again with a secret key as they arrive, before it stores or compares them. The codes of your friends in shared 3D views are hashed again in the same way; Orbiters keeps them in memory only, never in its database, and they are gone 2 minutes after the last report. "Let my VRChat friends find me" in Settings turns the codes of your friends off on this computer, and Orbiters is asked at once to delete those it sent. This protects you if Orbiters' database leaks. It does not protect you from Orbiters: with the key, one could test whether a code stands for a particular world, instance or person. The code of your instance for players, avatar drops and the avatar gun is **not** hashed again: it is never stored, but whoever knows an instance can compute its code.

<details>
<summary>Everything that leaves this computer, and when</summary>

**To Orbiters** (`orbiters.cc`, `api.orbiters.cc`). Its server log keeps each request's time, kind and a shortened IP address for at most 30 days. Database backups are kept for 30 days.

| | What is sent | When, and how to turn it off | How long Orbiters keeps it |
|---|---|---|---|
| **World sharing** | Codes of the world, the instance and the VRChat account you play, so that private 3D captures you may see appear inside VRChat. While one is shown to you, the list VRChat's world reads names you and that world, and anyone can read that list | Signed in and in a VRChat world, while a private 3D capture could show (yours, or shared with you): at each change, then every 5 minutes. **On by default**, and never before the app's notice about it was on your screen; turn it off in Settings › Privacy. Players, drops and the avatar gun (below) have their own switches | Only the latest place. Deleted when you leave, sign out or turn it off, and at the latest 24 hours after it was last sent |
| **Messages and "Want to play"** | Your VRChat ID, a public key, and codes of your VRChat friends, so that Orbiters knows who can write to whom. Messages are encrypted for the other person's app; Orbiters sees who writes to whom and when | **On by default**. Signed in to Orbiters and to VRChat in the app, **with that VRChat account linked to your Orbiters account and proven**: every 10 minutes. When the app cannot read which accounts are linked, it sends your ID alone to ask; the friends' codes follow only once Orbiters accepted the account. Signing out of either stops it, and so does "Let my VRChat friends find me" in Settings › Privacy | Friends' codes: 30 days after the app was last used. Messages: until delivered, at most 30 days. "Want to play": 37 days |
| **Shared 3D views** | Your VRChat ID and codes of the friends in your instance, so that you can show them a small 3D view | Signed in and in an instance, with N4N0 on **and your VRChat account linked and proven**: every 30 seconds, under the same rule as messages. Turning N4N0 or "Let my VRChat friends find me" off, or signing out, stops it | 2 minutes, in memory only |
| **Calls** | Your VRChat ID and codes of your VRChat friends; the call's connection data | **Off by default** (N4N0's settings): every minute while on, unless "Let my VRChat friends find me" is off | Presence 2 minutes, in memory; friends' codes 30 days |
| **VRChat account link** | The ID and the name of the VRChat account you play, to look it up and link it to your Orbiters account | **Only after you answer Yes** to the app's question, which it asks with what this computer knows | The link until you remove it |
| **Usage statistics** | Which pages and buttons are used and in what order, which animation your avatar has on Home, whether it is out on your desktop and moves smoothly there, processor/graphics card/memory use, VRChat's frame rate in VR, hardware models, a random installation ID. Never typed/spoken text, pictures, links, worlds, or people. Linked to your Orbiters account when signed in | **Nothing is sent before you press "Got it"** with its box checked (it is checked when the card opens) or use its switch in Settings › Privacy. Until then the counts wait on your computer; unchecked, they are deleted. Turning it off deletes what was waiting | With your account: at most 25 months, or until the account closes. Without: at most 400 days. The installation ID is replaced after 13 months at the latest |
| **Diagnostics** | Masked warnings, errors, crash records, and recent app log lines (VRChat IDs, names, IPs, and JSON values stripped); in VR, the models of your headset and controllers and how the headset is connected, never a serial number; your account when signed in | **As the usage statistics**, on the same card with a box of its own: nothing is sent before "Got it". Turn it off in Settings › Privacy, which deletes what was waiting ([docs/diagnostics.md](docs/diagnostics.md)) | As long as they help to fix problems; closing your account removes it from them |
| **Frame rate per world** | World ID, FPS, worn avatar, player count, avatar names (never who the players are), hardware models | **Off by default**; Settings › Privacy | 180 days |
| **Players, drops and avatars around you** | A code of your instance, to find what others there share; what you share there: a video or link, your VRChat ID | In an instance, for the hand player, drops and the avatar gun; each has its switch in N4N0's settings | Never stored: in the server's memory as long as they run, a drop's card 10 minutes |
| **Captures and photos** | Captures and photos you share, with the world and the instance they were taken in; likes, labels, comments. Your app also asks every minute whether something was shared with you | On use; the question while signed in | Until you delete them or close the account |
| **Worlds, events and galleries** | The IDs of the worlds, avatars, events and galleries shown, to load their details and pictures; what you search, like, comment or create. The list of all worlds with a public 3D picture, without saying which one you are in | When a page or menu shows them, or you pick them in the N4N0 world; the list also when you arrive in a world, unless "Worlds without a 3D picture" is off in Settings › Orbiters account, and when you take a 3D picture | What you create: until you delete it or close the account |
| **Invites** | The world and the instance you ask to be invited to, readable, and passed on to VRChat | Only when you press "Invite me" | Not stored |
| **Assistant and translation** | What you say or type to N4N0, the conversation so far, a short description of the moment (such as the world, the avatar, the last video) and its tools' results; text to translate if you chose Orbiters for it. **Orbiters passes these to an AI provider**, named on [orbiters.cc/legal/ai](https://orbiters.cc/legal/ai); with your own key, to the one you chose | Only when you use them | Not kept by Orbiters; the provider has its own terms |
| **World search** | Your search words, passed on to VRC Search (search.vrcwwt.com) without your account | When you or the assistant search | Answers for up to 12 hours, in memory |
| **Account and app** | Browser-paired sign-in (nothing typed in the app), which features your account has, the app's language, whether your feedback has an answer | Signed in: every few minutes to every hour | With your account |
| **Device sync** | Encrypted settings and lists for your other computers | Only where Orbiters offers it; has its switch in Settings | Until you delete them |
| **Automations and assets** | Automations you publish, get or let ChatGPT start, and their results; asset lists and what you like | On use | Until you delete them or close the account |
| **Projects** | Package and asset numbers, to find packages, updates and pictures; the avatar IDs in your Unity projects when you are not signed in to VRChat | On the Unity projects pages | Not stored |
| **Reports and ideas** | What their form shows; a performance or menu report carries no account | Only when you send one | Performance and menu reports 400 days; a problem's technical lines and picture until 90 days after it is closed, at most 400 days |
| **Updates** | The app's version and system, to find and download updates | 5 seconds after start, then every 30 minutes | Not stored |
| **VRChat bridge** | The version of the add-on, to update it | Only for accounts that have it | Not stored |

**To others**, from this computer directly. They see your IP address.

| To | What is sent | When |
|---|---|---|
| VRChat (`api.vrchat.cloud`, `pipeline.vrchat.cloud`, `files.vrchat.cloud`, `assets.vrchat.com`) | Requests with your own VRChat session | Only if you signed in to VRChat in the app |
| VRChat's media servers | Public image downloads (worlds, avatars, profiles) without cookies | When displayed |
| VRChat's status page (`status.vrchat.com`, and its graphs on `d31qqo63tn8lj0.cloudfront.net`) | Nothing about you | Every 5 minutes while a window or overlay shows |
| YouTube (`youtube.com`, `suggestqueries.google.com`, `i.ytimg.com`) | Search words; which videos, for their titles and pictures | When searching or showing videos, **and by itself, without a press, for each YouTube video VRChat's log says was played near you**, for its title |
| Avatar databases (avtr.icu, avtrdb.com) | Search words | When you search for avatars |
| GitHub (`github.com`, `release-assets.githubusercontent.com`) | A request for the same public N4N0 release file, without your account | Only when an update's download from Orbiters keeps stopping |
| GitHub, Hugging Face, Orbiters | Downloads of optional speech, OCR and translation models and tools (byte-verified); pictures of package owners | When installing them; when a package list shows |
| Unity (`services.api.unity.com`, `public-cdn.cloud.unity3d.com`, `packages.unity.com`) | Downloads of Unity and its packages | When installing them |
| VPM package repositories and their websites | Package listings and downloads; the sites' icons | On the Unity projects page |
| Chosen translation provider | Visible text to translate (including other players' chat in view): local AI app, LAN server, or Orbiters | Only while live translation is turned on |
| The address in a scanned QR code or chosen camera link | Standard web request (private off-screen view in VR; default browser on desktop) | Only when you open it |
| Discord (`cdn.discordapp.com`, `media.discordapp.net`) | Nothing but the pictures' addresses | When a gallery, an event or a comment shows a picture that is on Discord |
| Spotify (macOS) | Nothing but the cover's address, which Spotify's app gives | When the song playing in Spotify is shown |
| Your friend, and Cloudflare (`stun.cloudflare.com`, `turn.cloudflare.com`) | The call's encrypted sound | During a call |
| Discord webhook (Nightly) | The message set in an Automation flow | Only when that flow runs |

Every request to Orbiters is in [docs/what-is-sent.txt](docs/what-is-sent.txt), each with its row above; a test fails when the app gains one that is not. The private VRChat bridge add-on is not part of this repository and not covered by it. The website's [privacy notice](https://orbiters.cc/legal/privacy) covers the rest.

</details>

**Credential storage**: the Orbiters token is shared with Orbiters Unity tools in Unity's preferences folder, protected with Windows DPAPI for the current user. The optional VRChat session stores only VRChat's `auth` and `twoFactorAuth` cookies, DPAPI-protected, in `%LOCALAPPDATA%\Orbiters\vrchat-session.bin`; passwords and 2FA codes are never stored ([docs/vrchat-sign-in.md](docs/vrchat-sign-in.md)). Uninstalling can optionally remove settings, caches, and models; recordings are never removed by the uninstaller.

### Building from source

<details>
<summary>Build instructions, tests, and repository layout</summary>

Requirements:

- Rust stable with MSVC toolchain on Windows (Xcode Command Line Tools on macOS).
- CMake 3.x on the `PATH`.
- Access to the private `contracts` submodule ([Orbiters-cc/OrbitersContracts](https://github.com/Orbiters-cc/OrbitersContracts)), shared with Mixer. **Without access, the workspace does not build.**

```sh
git clone https://github.com/Orbiters-cc/Orbiters-N4N0.git
cd Orbiters-N4N0
git submodule update --init
cargo build --release -p orbiters-desktop -p orbiters-capture -p orbiters-reconstruct -p orbiters-voice -p orbiters-call
```

On Windows, add `-p orbiters-smooth-driver` for the SteamVR driver. Building `orbiters-voice` downloads prebuilt `sherpa-onnx` libraries (~8 MB) beside the binary. Runtime flags: `--hidden` starts in the tray; `--quit` stops the service.

Tests and lints run on temporary folders and recorded fixtures without touching real user data, VRChat, or the network:

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
```

Offscreen UI screenshots (never run a build without `--screenshot` or `--sandbox <dir>`):

```sh
target/release/orbiters-desktop --screenshot out --only launcher-where --language en --appearance orbiters:nunito:pattern-waves:accent
```

After dependency changes, regenerate third-party licences with `python scripts/third_party_licenses.py`. Release tooling (`cargo xtask`) is documented in [docs/releasing.md](docs/releasing.md); contributor rules are in [AGENTS.md](AGENTS.md).

#### Project layout

| Path | Role |
|---|---|
| `crates/orbiters-desktop` | Tray service (VRChat watchers, OSC, workers), desktop window, SteamVR and desktop overlays |
| `crates/orbiters-ui` | UI toolkit: themes, fonts, widgets, animations, offscreen and CPU painters |
| `crates/orbiters-core` | Settings, VRChat log reader, History, OSC/OSCQuery, Orbiters and VRChat API clients, diagnostics, DPAPI credentials |
| `crates/orbiters-i18n` | Translations in 10 languages plus optional furry English |
| `crates/orbiters-capture`, `orbiters-spout`, `orbiters-video` | Capture worker, Spout2 receiver, hardware MP4 video recording and framing |
| `crates/orbiters-reconstruct`, `orbiters-world-map` | GPU Gaussian splat trainer (WGSL/wgpu), live depth world map, 3D flight paths |
| `crates/orbiters-n4n0`, `orbiters-n4n0-core` | N4N0 runtime, menu, assistant client, saved states, automation flows and OSC routes |
| `crates/orbiters-voice`, `orbiters-audio`, `orbiters-sound` | Local CPU speech recognition (sherpa-onnx), WASAPI microphones and process audio, UI sounds |
| `crates/orbiters-openvr`, `orbiters-smooth`, `orbiters-smooth-driver` | Minimal SteamVR client, tracking smoothing, fast walk, and play space / tracker calibration driver |
| `crates/orbiters-booster` | FPS booster logic and undo journal |
| `crates/orbiters-qr`, `orbiters-translate`, `orbiters-web` | QR reading, live translation (OCR + placement), private off-screen web views |
| `crates/orbiters-projects` | Unity projects, VPM packages, templates, thumbnail studio, avatar setup |
| `crates/orbiters-setup`, `orbiters-update`, `orbiters-version`, `orbiters-home` | Installer/uninstaller, Ed25519-signed updates, sandboxed path resolution |
| `crates/orbiters-addon` | Protocol between the app and its private VRChat bridge add-on |
| `xtask/`, `contracts/` | Release tooling and private Mixer contract submodule |

</details>

### Releases and signing

Releases are built locally with `cargo xtask release`, tagged `desktop-v<version>`, and published on the [GitHub releases page](https://github.com/Orbiters-cc/Orbiters-N4N0/releases) and orbiters.cc ([docs/releasing.md](docs/releasing.md)).

- **Signed updates**: installed apps check for updates 5 seconds after start and every 30 minutes, download in the background (with HTTP Range resume), and install without interrupting recordings, reconstructions, or uploads. Each release manifest is signed with an Ed25519 release key whose public key (`crates/orbiters-update/update-key.pub`) is built into the app; size and SHA-256 are verified before installing. The update server holds no signing key.
- **Self-checking installer**: verifies every unpacked file's size and SHA-256 before moving files into place, rolling back on failure.
- **Authenticode**: binaries and installers are not Authenticode-signed yet; verify downloads against GitHub's SHA-256 digest with `Get-FileHash OrbitersSetup-<version>.exe`.

## Code signing policy

Windows code signing (Authenticode) of the programs and the setup is not in place yet; when it is, this section will
name the service and certificate used. Until then, only the update signature above applies.

| Role | Who |
|---|---|
| Committers and reviewers | [Members of the Orbiters-cc organisation](https://github.com/orgs/Orbiters-cc/people) |
| Approvers (who decide that a release is published and signed) | [Owners of the Orbiters-cc organisation](https://github.com/orgs/Orbiters-cc/people?query=role%3Aowner) |

The project has one maintainer today, who holds all three roles. Contributions from anyone else are reviewed by the
maintainer before they are merged.

Privacy: what the program sends over the network, and to whom, is in [Privacy and network use](#privacy-and-network-use).

## Reporting a problem

Open a [GitHub issue](https://github.com/Orbiters-cc/Orbiters-N4N0/issues) with the app version (shown at the bottom of the sidebar) and whether VR or desktop mode was used. Pull requests are welcome under the terms of the licence below.

Report security issues privately via GitHub or [orbiters.cc](https://orbiters.cc) with steps to reproduce.

## Licence

Orbiters - N4N0 is **free to use with readable source, not open source**, governed by the proprietary [Orbiters Desktop Licence](LICENSE.md). Unmodified copies from official channels may be downloaded and used, source may be read, and interoperable tools may be built with attribution; copying, modifying, or redistributing requires written permission. Copyright (c) 2026 Enzo DUTRA / blackorbit.

Third-party components retain their own licences: see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md). Recording what VRChat shows carries responsibilities toward world creators and other players as stated in the licence.

## Credits

Built with [egui](https://github.com/emilk/egui), [wgpu](https://github.com/gfx-rs/wgpu), [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) (Silero VAD and NVIDIA Parakeet), [ONNX Runtime](https://onnxruntime.ai/), PaddleOCR models, [vrc-get](https://github.com/vrc-get/vrc-get), [Spout2](https://github.com/leadedge/Spout2), and [Phosphor Icons](https://phosphoricons.com/), among the components listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). VRChat is a trademark of VRChat Inc.; this project is not affiliated with or endorsed by VRChat Inc. or Valve.
