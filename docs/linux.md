# Linux

Orbiters - N4N0 on Linux is being ported in streams (foundation first). It is not released, and nothing about VRChat has been tried
on a real Linux computer with Steam: do not tell anyone it works there.

## What it can do

`crates/orbiters-core/src/here.rs` is the one list: `HERE.<capability>` for this build, and `Here::WINDOWS`, `Here::MAC`, `Here::LINUX`.
A feature, page, setting or worker asks it by name, never "is it a Mac" or "is it Windows". Linux says only what its code does: a stream
turns its capability on when its code lands, and the pages follow. Windows has every one (a test says so). `here::LINUX` is for words
and looks alone.

## Where its code is

| File | What | Stream |
|---|---|---|
| `orbiters-core/src/proton.rs` | Steam's roots, VRChat's library and Proton prefix, Windows paths in it, its registry file (read only) | done |
| `orbiters-core/src/processes.rs` | the processes from `/proc`, without their threads, with their whole names | done |
| `orbiters-core/src/dpapi.rs` (`sealing`), `sealed.rs` | the key and seal of the session store, of what was said to N4N0 and of the bridge's keys, shared with the Mac's unsigned builds: the key is a file only the person can read (0600, `session-key` beside the settings) | done |
| `orbiters-core/src/disk.rs` | a disk's free space | done |
| `orbiters-desktop/src/controller/linux_vrchat.rs` | VRChat for Home and Where: what runs (done), starting it | L1 |
| `orbiters-desktop/src/linux/{tray,startup,open}.rs` | tray, start with the session, opening and revealing files | L2 |
| `orbiters-desktop/src/linux/{media,audio_devices}.rs`, `orbiters-sound/src/linux.rs`, `orbiters-audio/src/linux.rs` | sound, microphones, what plays | L3 |
| `orbiters-openvr/src/linux.rs` | SteamVR's client (the structures' layouts are in place) | L4 |
| `orbiters-desktop/src/linux/coverage.rs` | the coverage panel over the game | L7 |
| `orbiters-desktop/src/linux/update.rs`, `PLATFORM_FOLDER` and `linux_image_name` in `orbiters-update` | updates | L12 |

Everything else keeps its `cfg(not(windows))` arm, which does nothing or says why it cannot.

Two traps: `sysinfo` counts every thread as a process on Linux unless asked `.without_tasks()`, and Wine's threads are named
`VRChat.exe`; and OpenVR packs `VREvent_t` and `Compositor_FrameTiming` to 4 bytes there.

A project's disk is known by its file system's own number (`volume` in `orbiters-project-sync/src/scan.rs`), not by the device number Linux
gives it, which can be another after a restart. Only file systems that keep a file's number and its executable bit hold a synced project
(ext2 to ext4, Btrfs, XFS, F2FS, ZFS, bcachefs); on FAT, exFAT, NTFS or a network folder the project says to move it.

There is no tray: closing the window quits the app, so devices sync only while it is open. The My devices card says so, and that it does not
start with the session. Settings says it does not update itself.

Under Wayland a program cannot bring back its own minimized window: a second start does nothing one can see, the desktop's panel does. (Under X11 a
second start brings it back.)

Folders are followed with inotify (`linux_watch` in `orbiters-core/src/folder_watch.rs`): the pictures' and the synced projects'. A tree of more
than 4096 folders, or a system without room for more watches (`fs.inotify.max_user_watches`), is looked at now and then instead.
The menus follow the pictures' folders for the member's other devices elsewhere; here the service does (`worlds/followed.rs`): a picture or video
reaches them some ten seconds after it is saved. A change in a project takes up to a minute.

Letters Orbiters' own font lacks come from the fonts named in `orbiters-ui/src/fonts.rs`, else from the font fontconfig names for the letter
(`fc-match`): every distribution brings its own.

Not there yet, and said where one would look for it: sound and N4N0's ears (Settings, Voice & assistant), playing a video (the video's own page),
recording and VRChat's camera (Photos & captures), updates. On ARM, Home says that VRChat has no version for the processor.

On a Raspberry Pi 4 (V3DV, Mesa 24.2) drawing could begin before what an earlier command buffer of the same submission copied was there: torn
shapes and missing letters. `vendor/wgpu-hal` sends each command buffer in a submission of its own to Broadcom's GPU
(`ONE_COMMAND_BUFFER_PER_SUBMISSION`, see its ORBITERS.md).

There is no VRChat bridge for Linux (`orbiters-addon`'s `Platform::here`) and nothing sends input to the game.

## Checking

From Windows, for both triples (`c_char` is signed on one and not on the other), tests included, nothing linked:

    scripts/linux/check.sh setup      once: H:/n4n0-linux-t0 (N4N0_LINUX_T0), removed to undo
    scripts/linux/check.sh both       every crate Linux builds
    scripts/linux/check.sh mac -p orbiters-desktop --tests      what a change to shared code does on a Mac

The desktop app itself is linked for Linux from Windows too (zig is the C compiler and the linker; nothing listens and no container runs):

    scripts/linux/cross.sh setup      once, after check.sh setup: zig and its small wrapper in H:/n4n0-linux-arm64 (N4N0_LINUX_CROSS), removed to undo
    scripts/linux/cross.sh aarch64 build --locked -p orbiters-desktop      for glibc 2.31 and later

It is a build to try things with (not the release profile's full optimisation, unless `N4N0_FULL=1`), and it stops before the disk is full.

`scripts/linux/pi-desk.sh` is a desktop without a screen on the Raspberry Pi (`~/n4n0-linux/bin/n4n0-desk`): labwc on the Pi's own GPU, pictures of it,
mouse and keys (`pi-hands.py`), every folder private, memory capped. An app started in it has a `--sandbox` folder of its own and never an
account of a person's.

On the Raspberry Pi (arm64 Debian 12; it runs other things too: never build there but through this): everything but `orbiters-desktop`,
which needs more memory than it has.

    git push ssh://pi/home/orbit/n4n0-linux/n4n0.git HEAD:refs/heads/<branch>
    git -C contracts push ssh://pi/home/orbit/n4n0-linux/contracts.git HEAD:refs/heads/main
    N4N0_JOBS=1 scripts/linux/pi-bg.sh <stream> <branch> test --locked --no-fail-fast -p orbiters-core -- --test-threads=2
    scripts/linux/pi-wait.sh <stream>

`scripts/linux/pi-build.sh` is what it runs there (`~/n4n0-linux/bin/n4n0-build`): one build at a time, no swap, a memory cap, stopped when
the Pi has little memory left. `~/n4n0-linux/UNDO.txt` says how everything is removed. The heavy crates (core, projects, reconstruct)
want one job and one crate a turn.
