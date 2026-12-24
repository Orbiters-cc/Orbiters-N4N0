# Orbiters - N4N0

Orbiters - N4N0 is a free app that runs beside [VRChat](https://hello.vrchat.com/) on Windows. It translates the text
you read in a headset, takes 3D pictures of worlds with VRChat's camera, lets you walk faster in VR, puts a companion
called N4N0 on your avatar, and keeps your friends, pictures and Unity projects in one window. It works next to the
game, through what VRChat and SteamVR offer to other programs: it does not modify VRChat, inject code into it or read
its memory.

I'm blackorbit, and I build it on my own, for VRChat players like me. It is a beta: some parts are finished, others
are rough, and this README says which. The page with more pictures is [orbiters.cc/n4n0](https://orbiters.cc/n4n0).

![The app's Home: where VRChat will start, Play in VR and Play in Desktop, the VRChat profiles, the profile card and the friends list](docs/readme/home.webp)

<sub>Both pictures here are drawn by the app's own screenshot harness, with made-up people, worlds and accounts.</sub>

## Download and install

Download `OrbitersSetup-<version>.exe` from the
[latest release](https://github.com/Orbiters-cc/Orbiters-N4N0/releases/latest) and run it. It installs for your
Windows user only, in `%LOCALAPPDATA%\Programs\Orbiters - N4N0`, without administrator rights, and adds the app to
Windows' installed apps, so it can be removed from Settings › Apps like any other program. The setup offers a desktop
shortcut, starting with Windows (in the tray) and starting with SteamVR; all three can be changed later in the app's
Settings.

The setup is not code-signed yet, so Windows SmartScreen may warn about it ("Windows protected your PC": More info, then
Run anyway). See [Releases and signing](#releases-and-signing) for how releases are checked today.

| | |
|---|---|
| System | Windows 10 or 11, 64-bit. Recording VRChat's sound on its own (process loopback) needs Windows 11. |
| VRChat | The Steam version, on the same computer, for everything that reads the game (camera, log, overlays). |
| SteamVR | Optional. Needed for the headset features: the overlay in VR, fast walk, tracking smoothing, translation. |
| Accounts | None required. An Orbiters account adds sharing, events, N4N0's assistant and explorer points. |
| Disk | About 210 MB installed (the setup is about 90 MB). Speech models (about 490 MB) and translation models are downloaded only if you turn those features on. |
| macOS | Apple silicon, development pre-releases only so far: see [On a Mac](#on-a-mac). |

### Stable and Nightly

There are two update channels, and Settings › App & updates chooses between them.

- **Stable** versions are named `X.Y.Z` and marked *Latest* on the releases page. The link above and the download on
  orbiters.cc give the latest one.
- **Nightly** versions are named `X.Y.Z-nightly.N` and are pre-releases on the same page, each with its notes. They
  come out as the work is done, often several in a day, and some of what they hold has only been measured in my test
  room. An installed app follows Nightly unless you choose Stable.

A Stable version is a Nightly built again from the same commit, once it has held up. What is in Nightly and not yet
in Stable is listed [below](#only-in-nightly-builds).

## What works today

This is the Stable build. Most of it is also reachable inside VRChat, from the tiles beside its menus or from N4N0's
menu.

### Home, friends and several accounts

Home has **Where** and **Play**. Pick a world, an invite, an event or a previous instance, and Play in VR or Play in
Desktop starts VRChat there instead of your home world, through Steam, with the launch options you chose in Settings.
With several VRChat profiles on one computer you pick the profile under Play (`--profile`), and Settings › Accounts
lists the VRChat accounts linked to your Orbiters account.

The friends list shows who is in game, on the website or offline, in VRChat's favourite groups, with boops and invite
requests first. **Social** keeps one conversation per friend. Without a VRChat sign-in the list reads what
[VRCX](https://github.com/vrcx-team/VRCX) or VRCNext already keep on this computer (read only). Signing in to VRChat
inside the app is optional; Orbiters enables it account by account, and requests then go straight to VRChat with your
own session ([docs/vrchat-sign-in.md](docs/vrchat-sign-in.md)).

### Translation in VR

Off by default. When it is on, the app reads the text your headset shows a few times a second and lays each
translation over its text: signs, menus, chat. It shows them in the world, or only inside a small frame you hold and
look through. You choose who translates: an AI app on this computer (LM Studio, Ollama or llama.cpp's server), one on
your network, or Orbiters. With Orbiters, the text you see, other people's chat included, is sent to Orbiters. A
first look takes about a second ([docs/translate.md](docs/translate.md)).

![A frame held in the hand in VR: a sign, a chat and a poster in Japanese, with their English translations laid over them](docs/readme/translate.webp)

<sub>The hand-held frame over a made-up sign, chat and poster. The app drew this picture; it was not taken in VRChat.</sub>

### VRChat's camera: 3D pictures, recordings, QR codes, Translate

When VRChat's camera is open, the app adds tiles beside it: **3D of world**, **3D of people**, **Record**,
**QR code** and **Translate**. A 3D picture flies the camera for 1, 4 or 8 seconds while it records, after a timer of
0, 3, 5 or 10 seconds with a countdown you can read from the lens side. Pointing the camera at a QR code opens its
page: above the camera in a headset, in your browser in desktop mode. Translate translates what the camera's picture
shows.

3D pictures and recordings need N4N0's **capture kit** on the avatar you wear (added from Unity projects): it draws a
small strip into the camera's picture that carries the camera's exact position and depth. The app reads the camera's
picture over Spout (VRChat's Spout Stream option) and never needs your VRChat login for it.

### 3D captures and Worlds in 3D

Each recording or 3D picture becomes a capture in Photos & captures. The app trains it into Gaussian splats on your
graphics card (`orbiters-reconstruct`), shows it in a 3D view you can orbit and edit, and exports it as SPZ, GLB or
PLY ([docs/splat-exports.md](docs/splat-exports.md)). Captures can be sent to Unity through
[Mixer](https://github.com/Orbiters-cc/Mixer). In a world that gives no depth, the result looks flat away from the
camera's path.

Sharing is your choice, per capture: keep it on this computer, share it with chosen people, or make it public on
Orbiters. Public ones appear in **Worlds in 3D**, which searches VRChat's worlds and lists the ones that have a
capture. In a headset a capture shows around you or small in front of you, and a world's page has Join, Create
instance and Invite me.

### N4N0, the companion on your avatar

N4N0 is a prop you add to your avatar (Unity projects › **Add N4N0**, or Orbiters' My Avatar tool). In VRChat it
floats by you with a text panel everyone around can read. You talk to it by holding Talk, by touching it, or by
starting a sentence with "Nano". Speech is transcribed **on this computer**, and only the sentences meant for N4N0 go
to its assistant, which runs on Orbiters and has a free daily quota. It answers "who is online" and "where am I" by
itself, and can take a picture, set a friend alert, put back a saved avatar state or keep your GoGoLoco pose when you
change avatar. The N4N0 page can turn the assistant off and keep the rest.

**N4N0's menu** opens in VR from a button on your wrist, from the wake word, or from a controller button you choose
in SteamVR's bindings for Orbiters (none by default). It holds fast walk, YouTube, a 3D picture with a timer, the music that
plays, saved avatar states, tracking, previous instances and the QR code scanner.

### In VR

| Feature | What it does |
|---|---|
| Fast walk | While you walk with the stick, your tracked devices are carried along, so you cover more ground. Strength adds up to 8 m/s. Not in desktop mode. |
| Tracking smoothing | Eases the poses of the headset, controllers and trackers, each with its own strength. |
| FPS booster | One slider, Off · Background · Picture · Avatars. It keeps a change only if measured frames rise, and puts everything back ([docs/fps-booster.md](docs/fps-booster.md)). |
| Sound devices | Switches Windows' default output and input to the headset's while SteamVR runs, and back after. |
| Tiles beside VRChat's menus | Worlds in 3D, YouTube, Instances, Pictures, Ask N4N0 and All tools dock beside the Quick Menu and around the Action Menu's wheel, and go when the menu closes. |
| SteamVR dashboard | The app's Home is a dashboard tab, and can float beside you while VRChat keeps the controllers. |

Fast walk and tracking smoothing go through the app's SteamVR driver; see
[How it works](#how-it-works-with-vrchat-and-what-it-does-not-do).

### The rest of the window

- **Unity projects**: works with the same project list as the VRChat Creator Companion and ALCOM, without either
  running. Create a project from a template, open it in the Unity version it records, manage VPM packages and
  repositories, duplicate a project with its exact package versions, see its avatars and disk use, and add N4N0 or
  the capture kit to an avatar ([docs/unity-projects.md](docs/unity-projects.md)).
- **Photos & captures**: your VRChat pictures and captures by world and instance. The photo editor works on copies;
  the original file is never written ([docs/photo-editor.md](docs/photo-editor.md)).
- **Visited worlds** and **Video history**: every world you visited and every video a world's player played, read
  from VRChat's log files and kept after VRChat deletes them. **Previous instances** lets you go back.
- **Public Avatars**: featured public avatars and your public favourites, with filters and an Equip button
  ([docs/public-avatars.md](docs/public-avatars.md)).
- **Events**: the events published on Orbiters, your VRChat groups' events and the ones you follow.
- **YouTube search**: suggestions as you type and Copy link for a world's video player, with no account and no key.
- **VRChat's server status**, in the sidebar and beside VRChat's menus.
- **Footprint**: what the app and VRChat use on this computer, counted as Task Manager counts. Idle, the app stays
  under 400 MB; the translation and speech models add to that while they are loaded.
- **Free space**: cleans VRChat's cache from a checklist with sizes.

The whole app is in English, French, Spanish, Brazilian Portuguese and Japanese. Settings › Appearance changes its
colours, font and background.

### Only in Nightly builds

Each of these says how far it was tested. "In my test room" means a SteamVR session with an emulated headset, not a
headset on a head.

- **Steadier translation labels in VR**: a label stays when a check comes late, labels blink less, and a short word
  that does not translate back gets no label. Measured in my test room.
- **Round buttons on VRChat's camera in VR**, in place of the tiles, with the timer and the quality on two arcs.
- **Reposition**: reads five small marks your avatar draws on the camera and puts the buttons on it in about half a
  second. It needs the current N4N0 on the avatar, uploaded again. **Line up** moves them by hand. Measured in my test
  room; I have not confirmed it in a headset yet.
- **Translation in desktop mode** that follows the view as you turn. Not proven on a real screen yet.

### Not open yet

- **Calls** between two apps appear in the menus but say *Coming soon*.
- **VRChat bridge**: an add-on for the accounts that have it, which this repository does not hold. For everyone else
  Settings shows nothing and nothing listens. The app's side of it is in [docs/addon.md](docs/addon.md).

### On a Mac

There are development builds for Macs with Apple silicon (a `.dmg` on some pre-releases). VRChat has no Mac version,
so what reads VRChat on the same computer has nothing to read there (SteamVR features, the log). The rest works: Unity
projects, Photos & captures and their reconstruction, the 3D view and editors, Events, N4N0 and its menu, and OSC with
VRChat on another device of the network. Play can also start VRChat on the Mac in desktop mode, one at a time, through
`obelisk-cli`, a separate GPL-3.0 program from the [Orbiters-cc/Obelisk](https://github.com/Orbiters-cc/Obelisk) fork,
downloaded from that fork's releases; none of its code is in N4N0. VRChat's camera, with the 3D pictures and
recordings that need it, is there with `obelisk-cli` 0.1.15 or later.

## How it works with VRChat, and what it does not do

Orbiters - N4N0 talks to VRChat only through what VRChat and SteamVR offer to other programs, plus ordinary Windows
interfaces. Each line below is what the code does; the comments of each module say the same.

| Interface | Used for |
|---|---|
| [OSC and OSCQuery](https://docs.vrchat.com/docs/osc-overview) | Avatar parameters (N4N0, saved states, the capture kit), opening the camera in Stream mode while recording. |
| VRChat's log files (`output_log_*.txt`) | Read only: the current world and instance, who joined, the avatar worn, the videos played. |
| Spout (VRChat's Spout Stream camera option) | The camera's picture for recordings, 3D pictures and the QR code scanner. |
| Steam | Play starts VRChat with `steam -applaunch 438100` and documented launch options, so Easy Anti-Cheat starts as usual. |
| SteamVR (OpenVR) | Overlays for the tiles and panels, controller actions, the compositor's eye picture (camera tools, translation), the `supersampleScale` setting (FPS booster). |
| The app's SteamVR driver | `driver_orbiters_smooth.dll`, registered with SteamVR at first start and loaded by SteamVR into its own server. It eases device poses for tracking smoothing and adds fast walk's movement. It does nothing until one of those is on. It touches SteamVR's pose pipeline, not VRChat. |
| Windows Graphics Capture | In desktop mode only, small parts of VRChat's window, while a key was just pressed or a menu shows, to know where VRChat's menus and camera are. |
| A low-level mouse hook | In desktop mode only, while Left Alt is held with VRChat's wheel open, so the mouse can point at the ring of tiles. |
| VRChat's web API | Only if you sign in to VRChat in the app (opened per account), with your own session: friends, profiles, invites, boops, instances. |

What it does **not** do:

- No injection into VRChat, no reading or writing of its memory, no handle opened on its process, nothing done to or
  around Easy Anti-Cheat, no files of VRChat's modified.
- The FPS booster never changes VRChat's priority or settings: it changes other programs' priority (Windows'
  efficiency mode) and SteamVR's own setting, records every change before making it, and puts it back, even after a
  crash. VRChat's own graphics settings are listed for you to change in VRChat yourself.
- It does not ask for your VRChat password to work. The optional VRChat sign-in sends it only to VRChat.

## Privacy and network use

What stays on this computer: your recordings and their reconstruction, the VRChat log reading, speech recognition
(NVIDIA Parakeet through sherpa-onnx, on the processor), the friends data read from VRCX or VRCNext, your pictures
unless you share them, and your Unity projects.

What leaves it, and to whom:

| Destination | What is sent | When |
|---|---|---|
| Orbiters (`orbiters.cc`) | Sign-in (a browser pairing; nothing is typed in the app), the update feed and setups | When signed in; update checks always |
| Orbiters | Captures and pictures you share, world likes, labels and comments, explorer points, events and galleries | When you use those features |
| Orbiters | The sentences meant for N4N0 (typed, or transcribed here) and its answers | When the assistant is on and you talk to N4N0 |
| Orbiters | **Beta usage statistics**: which pages and buttons are used and in what order, the app's and the computer's processor, graphics and memory use, VRChat's frame rate in VR, hardware models. Never what you type or say, pictures, links, worlds or people. Linked to your Orbiters account when signed in. | **On by default** during the beta; a notice in the window says so; turning it off in Settings deletes what was waiting |
| Orbiters | Your frame rate per world, with the world, your avatar, the number of people and their avatars' names (never who they are) | Off by default; Settings turns it on |
| Orbiters | The ids of avatars in your Unity projects, for their thumbnails | When you are not signed in to VRChat |
| VRChat's picture servers | Ordinary downloads of public pictures (worlds, avatars, profiles), without any cookie | When a page shows them |
| VRChat (`api.vrchat.cloud`, `files.vrchat.cloud`, `assets.vrchat.com`) | Requests with your own VRChat session | Only if you signed in to VRChat in the app |
| YouTube (`youtube.com`, `suggestqueries.google.com`, `i.ytimg.com`) | Your searches; titles and thumbnails of videos in your history | When you search or open Videos |
| GitHub releases (k2-fsa), Hugging Face | Model downloads (speech, text reading, translation) | Only when you install those models |
| A translation service you choose | The text to translate, other people's chat included when it is in view: an AI app on this computer, one on your network, or Orbiters | Only with translation on |
| VPM package repositories | Package listings and downloads | On the Unity projects page |
| The page a QR code points to | An ordinary web request, in a private off-screen view (in a headset; your browser in desktop mode) | When you open a scanned code |

Where credentials are kept: the Orbiters sign-in is shared with the Orbiters Unity tools in Unity's preferences folder,
protected with Windows' DPAPI for your Windows user. The optional VRChat session keeps only VRChat's `auth` and
`twoFactorAuth` cookies, DPAPI-protected, in `%LOCALAPPDATA%\Orbiters\vrchat-session.bin`; passwords and codes are
never stored ([docs/vrchat-sign-in.md](docs/vrchat-sign-in.md)). The uninstaller can remove settings, caches and models
too; your recordings are never removed by it.

## Building from source

Requirements:

- Rust stable with the MSVC toolchain on Windows (Xcode's command line tools on a Mac).
- CMake 3.x on the `PATH` (the calls worker compiles the Opus codec).
- Access to the `contracts` submodule, [Orbiters-cc/OrbitersContracts](https://github.com/Orbiters-cc/OrbitersContracts),
  the formats shared with Mixer. **It is a private repository today: without access the workspace does not build.**

```sh
git clone https://github.com/Orbiters-cc/Orbiters-N4N0.git
cd Orbiters-N4N0
git submodule update --init
cargo build --release -p orbiters-desktop -p orbiters-capture -p orbiters-reconstruct -p orbiters-voice -p orbiters-call
target/release/orbiters-desktop
```

Those five programs are the ones a release packs. The app looks for its workers (`orbiters-capture`,
`orbiters-reconstruct`, `orbiters-voice`, `orbiters-call`) next to its own executable. On Windows, add
`-p orbiters-smooth-driver` for the SteamVR driver that fast walk and tracking smoothing use. Building `orbiters-voice`
downloads sherpa-onnx's prebuilt libraries (about 8 MB, from k2-fsa's GitHub releases) and places them next to it.
`orbiters-desktop --hidden` starts in the tray, `--quit` stops it.

Tests and lints:

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
```

Tests never touch the person's own folders, the registry, VRChat or the network: they run on temporary folders and
recorded replies. The interface can be reviewed without a window:

```sh
target/release/orbiters-desktop --screenshot out --only launcher-pictures-cached --language fr --appearance orbiters:nunito:pattern-waves:accent
```

renders one page offscreen with made-up data, in a language and a look (this README's pictures were made so; without
`--only` it renders every scenario). After a dependency change, regenerate the licence file with
`python scripts/third_party_licenses.py`.

Releases are made with `cargo xtask` (`bump`, `dist`, `publish`, `release`, `promote`, `github`):
[docs/releasing.md](docs/releasing.md) has every step, and [AGENTS.md](AGENTS.md) has the rules a change to this
repository follows. The other notes are in [docs/](docs/).

## Project layout

| Path | What it is |
|---|---|
| `crates/orbiters-desktop` | The app: the tray service (VRChat watchers, OSC, workers), the window, the SteamVR and desktop overlays |
| `crates/orbiters-ui` | The interface toolkit: theme, fonts, widgets, animations, offscreen and CPU painters |
| `crates/orbiters-core` | Shared logic: settings, VRChat log, OSC/OSCQuery, the Orbiters and VRChat API clients, credential storage |
| `crates/orbiters-i18n` | Every text of the app in its five languages |
| `crates/orbiters-capture` | Capture worker: Spout frames, the capture kit's strip and depth, session bundles |
| `crates/orbiters-reconstruct` | Reconstruction worker: Gaussian splats trained on the GPU (WGSL on wgpu) |
| `crates/orbiters-n4n0`, `orbiters-n4n0-core`, `orbiters-n4n0-mobile` | N4N0: its runtime, menu, assistant client, saved states; the phone core |
| `crates/orbiters-voice` | Speech worker: voice detection and transcription on the CPU (sherpa-onnx) |
| `crates/orbiters-call` | Calls worker (WebRTC, Opus); calls are not open yet |
| `crates/orbiters-audio`, `orbiters-sound` | Microphones and process audio (WASAPI); the interface's sounds |
| `crates/orbiters-openvr` | A minimal SteamVR client: poses, overlays, input, mirror textures |
| `crates/orbiters-smooth`, `orbiters-smooth-driver` | Tracking smoothing and fast walk: the shared control block and the SteamVR driver |
| `crates/orbiters-booster` | The FPS booster's logic and its undo journal |
| `crates/orbiters-world-map` | The live map of a VRChat world from depth frames, and the flight of a 3D picture of the world and of a scan through it |
| `crates/orbiters-qr`, `orbiters-translate`, `orbiters-web` | QR reading, live translation (OCR and placement), private off-screen web pages |
| `crates/orbiters-projects` | Unity projects, VPM packages, templates, avatar setup |
| `crates/orbiters-spout` | Spout2 receiver and test sender (Direct3D 11); on a Mac, a receiver of what the engine publishes of VRChat's |
| `crates/orbiters-setup`, `orbiters-update`, `orbiters-version` | The setup and uninstaller, signed releases and updates (two channels), the version |
| `crates/orbiters-home` | The person's own folders, or a sandbox's stand-ins for them: the only crate that asks the system where they are |
| `crates/orbiters-sync`, `orbiters-link`, `orbiters-pictures`, `orbiters-devices-peer` | One account's own devices working as one: device keys and the encrypted mailbox client, the direct link between devices, pictures across them, a headless test device |
| `crates/orbiters-addon` | What the app and its add-on (the VRChat bridge, a program of its own) say to each other |
| `xtask/` | Release tooling: `cargo xtask keygen / bump / dist / publish / release / promote / channels / github` |
| `contracts/` | Submodule: formats shared with Mixer (private, see [Building](#building-from-source)) |

## Releases and signing

Releases are built on my computer with `cargo xtask release`, not on a hosted CI. Each version, Nightly or Stable, is
tagged `desktop-v<version>` and published on the [releases page](https://github.com/Orbiters-cc/Orbiters-N4N0/releases)
with its setup and its notes, and on orbiters.cc for installed apps ([docs/releasing.md](docs/releasing.md)).

How a release is checked today:

- **Updates are signed.** Installed apps look for a new version 45 seconds after they start and every 4 hours,
  download it in the background and offer **Restart to update**; a running recording, reconstruction or upload is
  never cut by it. Each release is described by a file signed with the project's Ed25519 release key; the
  public half (`crates/orbiters-update/update-key.pub`) is built into every app. An installed app checks that
  signature, then the setup's size and SHA-256, before installing anything. The server holds no key, so a compromised
  server cannot make an app install anything.
- **The setup checks itself.** It holds a compressed payload whose index lists each file's size and SHA-256, unpacks
  and checks it before moving files into place, and puts the old files back if a move fails.
- **The setup and programs are not Authenticode-signed yet.** GitHub shows each asset's SHA-256 digest on the release
  page; a downloaded setup can be compared with `Get-FileHash OrbitersSetup-<version>.exe`.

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

Open an [issue](https://github.com/Orbiters-cc/Orbiters-N4N0/issues) and say which version you run (it is at the
bottom of the app's sidebar) and whether you were in a headset or in desktop mode. **Suggest**, on the app's Home,
sends me a note without leaving the app. Pull requests are welcome too; note the licence below: contributions are
accepted, but the code may not be reused or redistributed without permission.

Please report security problems privately rather than in a public issue, through my GitHub profile or
[orbiters.cc](https://orbiters.cc), and give enough to reproduce them.

## Licence

Orbiters - N4N0 is **free to use with readable source, but not open source**: it is under the proprietary
[Orbiters Desktop Licence](LICENSE.md). You may download and use unmodified copies from the official channels, read
the source, and make tools that talk to it with attribution; copying, modifying or redistributing it needs written
permission. Copyright (c) 2026 Enzo DUTRA / blackorbit.

Third-party components keep their own licences: see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and the full
texts in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md), both shipped with the app. Recording what VRChat shows
comes with responsibilities toward world creators and other players, which the licence states.

## Credits

Built on [egui](https://github.com/emilk/egui) and [wgpu](https://github.com/gfx-rs/wgpu),
[sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) with Silero VAD and NVIDIA Parakeet,
[ONNX Runtime](https://onnxruntime.ai/), PaddleOCR's models, [webrtc-rs](https://github.com/webrtc-rs/webrtc),
[vrc-get](https://github.com/vrc-get/vrc-get) (ALCOM's VPM resolver), the
[Spout2](https://github.com/leadedge/Spout2) protocol and [Phosphor Icons](https://phosphoricons.com/), among the
components listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). VRChat is a trademark of VRChat Inc.; this
project is not affiliated with or endorsed by VRChat Inc. or Valve.
