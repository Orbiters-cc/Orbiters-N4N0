# Measuring N4N0's memory (batch 1130, stream O)

"Almost 500 MB seems like a lot for a lightweight companion app." How the memory was measured, what holds it, and the guard
that keeps the idle numbers from growing back. The full report with every number: `night-1119/batch-1130/O.md`.

## Which number

- **Private working set** (Task Manager's "Memory" column): the pages of RAM a process has for itself. This is what the
  N4N0 page's Footprint card shows since batch 1130, for the service and every program it started (`children::running`),
  then each by what it is. Before, the card summed whole working sets, which also count the system's DLLs and the GPU
  driver every program shares: about 2.5 times the window's own memory.
- **Commit** (private bytes): what the process committed, paged out or not, including the GPU driver's allocations in
  system memory (a D3D12 upload heap is one). The budget below holds this one: it is the one that grows when graphics
  memory is not given back.
- **Graphics memory**: Windows' "GPU Process Memory" counters per adapter (dedicated = VRAM, shared = system memory the GPU
  uses, counted in commit too).

## How

- `orbiters-desktop --gpu-bench tour [--gpu graphics-card] [--rounds n] [--rest s] [--budget-mb m]` (`bench.rs`): the real
  window over stand-in data in private folders (`ORBITERS_HARNESS_FIXTURES=<pack>` for captures and world pictures). Home at
  rest, then every page, Home's features and the 3D view of `--session` (opened, then closed), back to Home and `--rest`
  seconds there, `--rounds` times. After each step it prints this process's private working set, commit, working set and
  heap (`perf::own`), the GPU allocations of the window's device and the textures; after each rest, the GPU allocations by
  kind. `--budget-mb` fails the run (exit code 1) when the commit after the last rest on Home is over it.
- `--gpu-bench live --backdrop <id>`: one background, animated.
- `--world-sequence <out>` (`overlay/worlds/sequence.rs`): the SteamVR overlay's 3D captures one after another, with its
  private bytes and graphics memory after each; nothing else of the overlay runs without SteamVR.
- From outside, read-only: the scripts in `night-1119/batch-1130/O/tools/` (`memmap.py`: a process's address space by
  module and by allocation, with residency and the GPU counters; `tree.py`: a process tree's counters; `d3d12dev.py`: what one
  idle D3D12 device costs on each adapter; `startup.py`: the window's start).

## The guard

On a release build, on the computer of record (RTX 4080 + UHD 770):

    orbiters-desktop --gpu-bench tour --gpu graphics-card --rounds 2 --rest 20 --budget-mb 300

Home at rest starts at about 133 MB of commit (162 before batch 1130); with every page and two 3D views opened and closed
it must come back under 300 MB (259 MB after batch 1130, 375 MB before). A test holds the 3D view's part without a window:
`app::tests::a_3d_view_left_unseen_for_a_minute_closes_and_gives_its_memory_back`; and
`gpu::tests::the_window_keeps_only_the_gpu_it_draws_on` the adapters'.

Since batch 1202 the tour also opens Public Avatars each round. On 0.3.13-dev.52+ it ended at 273 MB (249 after round 1);
one run of dev.52 while the PC's commit was near its limit ended at 324 with the GPU driver's blocks 64 MB instead of 52, so
read a run over 300 twice before blaming a page: compare the "GPU allocations ... in blocks of" figures first.

## The two models (batch 1202)

Most of what Task Manager shows beyond the window and the panels is two models, each in its own place:

- **Live translation** (`orbiters-translate`, the built-in M2M100 418M int8): 956 MB loaded, in the process that reads
  (the SteamVR overlay in VR, the panels beside VRChat's menus on the desktop), for as long as translation is on. Each
  decoder step needs ~520 MB of scratch (the 128112×1024 output layer in fp32) and ONNX Runtime's arena kept ~1 GB of it:
  2028 MB while on. The translator thread now calls `Translator::rest` after `core::QUIET` (2 s) without lines; `Builtin`
  gives the scratch back with one tiny shrinking run: 962 MB at rest, 163-200 ms once, speed per line unchanged. Check:

      ORBITERS_ONNXRUNTIME=<onnxruntime.dll> translate_memory --lines 24 --max-mb 1300   # examples/translate_memory.rs

  (fails when private bytes after the rest are over 1300 MB; 2028 before, 962 after). The other options measured (no arena:
  958 MB but 2.4x slower; shrink every run: 1005 MB, 2.4x slower; exact-size arena: 1998 MB) are switches in `ocr.rs`.
- **N4N0's ears** (`orbiters-voice`, Parakeet 0.6B int8): 700 MB while loaded, loaded on first use or when the Ask page or
  N4N0's VR menu opens (2.7 s cold), let go after 5 idle minutes, or after 30 s idle when the PC has under 2 GB (or an
  eighth) of memory free. A sentence spoken after that waits the 2.7 s once.

## The overlay's soak (round 2)

The SteamVR overlay grew from 75 MB to 1-4 GB over a VR session (the owner's log). The cause: each opening of VRChat's
camera made a new eye reader with a D3D11 device of its own, and a device SteamVR has handed a mirror texture
(`GetMirrorTextureD3D11`) is never freed (98 MB of commit and 15 driver threads each, for good). The readers now share one
device (`orbiters_openvr::mirror::shared_device`). The same held for the 3D view's SteamVR side, a D3D11 device made at each
warm-up whose textures SteamVR showed (17.7 MB and 15 threads each, for good): one device a GPU now
(`overlay::worlds::interop`). Never make a D3D11 device per use in the overlay when SteamVR is handed anything of it: keep one.

    orbiters-desktop --overlay-soak --parts eye,camera,overlay-tex --cycles 8 --growth-budget-mb 5   # SteamVR running (the VR sandbox)
    orbiters-desktop --overlay-soak --parts worlds,tab --cycles 10 --growth-budget-mb 25   # anywhere

each part made, used and dropped n times; it fails when a part's commit grew past the budget from its second use to its
last (before the fix the eye part grew 98 MB a use; after, 0). In the sandbox, a debug build only (release builds leave the
sandbox's SteamVR alone): `ORBITERS_VR_SANDBOX_ROOT=<worktree>/tools/vr-sandbox`. The thread census of a running process
(`tools/threads.py` in the batch folder) names who holds the threads: a leaked device shows as NVIDIA driver threads.
