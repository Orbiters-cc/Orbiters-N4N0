# macOS Performance Audit & Measurements (`mac/b1221-perf`)

**Status: Stopped on disk-space guard (`df -h /` dropped to 4.9 GiB free, currently 11 GiB free — below the 12 GiB stop limit).**

- **Machine**: Apple M3 (8 cores, 16 GB unified memory), macOS 27 (Darwin 27.0.0), `lowpowermode 0`.
- **Shared target dir**: `/Users/blackorbit/Orbiters-N4N0/target` (`32G debug`, `6.8G release`, `4.5G dist`, `1.6G mac-1221b`, `1.3G x86_64-pc-windows-gnu`; plus ~6 GiB swap while 4 concurrent delegates built/tested).
- **Branches / commits**:
  - Last Mac release baseline: `0.3.15-nightly.14` (`a455100bd`), pre-built release binary at `/Users/blackorbit/Orbiters-N4N0/target/dist/0.3.15-nightly.14/Orbiters - N4N0.app/Contents/MacOS/orbiters-desktop`.
  - Base branch: `mac/b1221` (`3611d63c1`, `origin/main` `dc6bc2212` + ledger). Base `--release` build (`cargo build --release -p orbiters-desktop --bin orbiters-desktop`) was cancelled at 34 min during final ThinLTO emission when `df -h /` fell below 12 GiB (`9.0 Gi -> 6.9 Gi -> 4.9 Gi`), so **base `3611d63c1` release numbers and after-optimisation numbers are not yet measured**.

---

## 1. Collected Baseline Measurements (`0.3.15-nightly.14`, `a455100bd`, release build)

All runs below used the shipped release binary `/Users/blackorbit/Orbiters-N4N0/target/dist/0.3.15-nightly.14/Orbiters - N4N0.app/Contents/MacOS/orbiters-desktop` with isolated temporary sandboxes (cleaned up after each run; never touching real folders or owner accounts). Machine load averages are noted beside each group.

### 1.1 Window Memory Tour (`--gpu-bench tour --budget-mb 300`, 2560×1640 Retina, 2 rounds)
Command:
```sh
"/Users/blackorbit/Orbiters-N4N0/target/dist/0.3.15-nightly.14/Orbiters - N4N0.app/Contents/MacOS/orbiters-desktop" \
  --gpu-bench tour --budget-mb 300 --gpu integrated
```
Result: **PASSED** (under 300 MB budget), but **textures never shed** across rounds (`+46.3 MB` growth from Initial Rest to Round 2 Rest):
- Initial Rest (Home): `phys_footprint` **195.4 MB**, RSS 93.7 MB, heap 14.8 / 52.0 MB, 5 textures (2.0 MB).
- Peak (Round 1 Settings / Round 2 Sessions): **261.6 MB** / **261.8 MB**, 9 textures (8.3 MB).
- After Round 1 Rest: **221.5 MB**, heap 23.3 / 72.1 MB, **9 textures (8.3 MB)**.
- After Round 2 Rest: **241.7 MB**, RSS 68.6 MB, heap 23.7 / 72.1 MB, **10 textures (8.5 MB)**.

### 1.2 Animated Backgrounds (`--gpu-bench backgrounds --gpu integrated --frames 60`, 3 runs, load avg 64–80)
Command (repeated 3×):
```sh
"/Users/blackorbit/Orbiters-N4N0/target/dist/0.3.15-nightly.14/Orbiters - N4N0.app/Contents/MacOS/orbiters-desktop" \
  --gpu-bench backgrounds --gpu integrated --frames 60
```
Apple M3 Metal (no timestamps inside a pass: submission-to-completion wall time per frame; median of 3 run-medians):

| Scene | 1280×820 (3 runs, ms) | 1280×820 median | 2560×1440 (3 runs, ms) | 2560×1440 median |
|---|---:|---:|---:|---:|
| `aero-shards` | 1.665, 1.963, 1.828 | **1.828 ms** | 2.352, 2.390, 2.479 | **2.390 ms** |
| `aero-shards-2` | 7.687, 7.869, 7.571 | **7.687 ms** | 11.635, 7.295, 6.857 | **7.295 ms** |
| `neon-glyphs` | 7.063, 7.698, 7.470 | **7.470 ms** | 8.073, 8.106, 7.617 | **8.073 ms** |
| `grainient` | 0.925, 0.764, 0.727 | **0.764 ms** | 0.778, 0.799, 1.019 | **0.799 ms** |
| `gradient-waves` | 2.345, 1.522, 1.729 | **1.729 ms** | 2.220, 2.399, 2.720 | **2.399 ms** |
| `pattern-waves` | 1.399, 1.270, 1.506 | **1.399 ms** | 2.032, 2.314, 2.709 | **2.314 ms** |
| `gradient-ascii` | 1.974, 1.982, 1.523 | **1.974 ms** | 2.783, 2.979, 2.904 | **2.904 ms** |
| `leaf-shadow` | 1.093, 1.187, 1.189 | **1.187 ms** | 1.192, 1.143, 1.200 | **1.192 ms** |
| **Mean of medians** | | **3.005 ms** | | **3.421 ms** |

### 1.3 Live & Scroll Window Frame Intervals (`--gpu-bench live` / `scroll`, 2560×1640 Retina, 3 runs)
Note: `0.3.15-nightly.14` does not have `--gpu-bench frametime` (added in `0.3.17-nightly.5`).
- `--gpu-bench live --gpu integrated --warmup 2 --seconds 6` (load avg 17–42):
  - p50 frame interval across 3 runs: `[68.45, 68.24, 68.56]` -> **median 68.45 ms** (15.3 fps).
- `--gpu-bench scroll --gpu integrated --warmup 2 --seconds 6` (load avg 19–38):
  - p50 frame interval across 3 runs: `[16.66, 16.67, 16.67]` -> **median 16.67 ms** (60.3 fps vsync-capped); max `[34.71, 32.46, 27.41]` -> **median max 32.46 ms**.

### 1.4 Process Memory & Idle CPU (`0.3.15-nightly.14`)
- **Tray (`--hidden --sandbox`, 2 processes: service + always-on `orbiters-capture worker`)**:
  - Total `phys_footprint`: **29.8 MB** (`26.3 MB` service + `3.4 MB` `orbiters-capture worker`), RSS `60.3 MB` (`49.8` + `10.5`), **50 threads** (`47` + `3`).
  - Service-only idle CPU (15s sample): **0.10%** (`15.3 ms` over `15.0s`).
- **Home window open (`--hidden --sandbox` + `--show --sandbox`, 3 processes, 10s settle + 10s sample)**:
  - Total `phys_footprint`: **median 234.1 MB** (peak 240.0 MB), RSS `156.3 MB`, **62 threads**:
    - Service: `24.1 MB` phys, `44.9 MB` RSS, `49` threads, `0.01%` idle CPU.
    - `orbiters-capture worker`: `3.4 MB` phys, `8.8 MB` RSS, `3` threads, `0.00%` idle CPU (always running on `0.3.15-nightly.14`; retired on demand in `0.3.17-nightly.4`).
    - Window (`--window`): `206.6 MB` phys, `102.4 MB` RSS, `10` threads, `0.11%` idle CPU.
- **Idle frames & idle service**:
  - `--idle-frames --warmup 4 --seconds 15` (unfocused): `0 frames/min` on all pages except `states`: `4 frames/min` (`pages/mod.rs:657`).
  - `--idle-service --settle 5 --seconds 15`: `8.0 publishes/min`, `4.0 controller loop turns/min` (`n4n0`). Per-thread switch count is not supported on macOS.
- **Mac overlay panels process idle (`--orbit-lab desk <dummy_pid>`, 3 runs, load avg 19–114)**:
  - Idle CPU: `[0.120%, 0.112%, 0.209%]` -> **median 0.120%** (`~2.1 turns/s` at `REST_AWAY = 500 ms`).
  - `phys_footprint`: `[17.2, 13.8, 13.6]` -> **median 13.8 MB**; RSS `[34.4, 43.0, 32.2]` -> **median 34.4 MB**, 9 threads.
- **Window open time (`--show --sandbox` to existing hidden service, 3 runs via `CGWindowListCopyWindowInfo`)**:
  - Visible window: `[872, 368, 388]` -> **median 388 ms** (run 1 = cold sandbox setup), PLUS `SPLASH = 1.9 s + SPLASH_FADE = 0.55 s` (`app.rs:19-20` in `a455100bd`) = **~2,838 ms** to first interactive page.
  - Note: `0.3.15-nightly.14` does not allow `--page Home` with `--sandbox` (`harness.rs:58` in `a455100bd`).

### 1.5 Benchmarks / Tools That Cannot Run on macOS
- `--orbit-paint-bench`: gated `#[cfg(windows)]` in `crates/orbiters-desktop/src/main.rs:278` (imports `orbiters_openvr::gpu`). Nearest real Mac measurement once disk is clear: release micro/sheet benchmark in `crates/orbiters-ui/src/software.rs` (`cargo test --release -p orbiters-ui ... -- --ignored --nocapture`).
- `--vr-idle-bench` and `memory-bench.py --states vr_*`: Windows-only (`HERE.vr_overlay == false` on macOS). Nearest Mac equivalent: `--orbit-lab desk` idle CPU/memory for the `desktop_mac` panels process.
- `crates/orbiters-translate/examples/translate_memory.rs`: Live translation is disabled on macOS (`HERE.reads() == false`), no M2M100 ONNX models are shipped/installed on this Mac, and `memory_and_peak()` returns `(0.0, 0.0, 0.0)` under `#[cfg(not(windows))]`.

---

## 2. Source Audit of Windows Optimisations (Nightlies `0.3.17-nightly.4` – `.25`) on macOS

Status column: **Applies (needs base number)** / **Does not apply (Windows-only)** / **Gap / Missing on Mac**.

| Nightly | Optimisation | macOS Status | Source Evidence & Notes |
|---|---|---|---|
| `.4` | Automatic window & page memory shedding (`CacheTracker`, `pages/lifecycle.rs`) | **Applies (partial gap to test)** | `app.rs:2107-2118` wires `self.cover.visible()` -> `let_go_of_unseen_with`. `watchers.rs:438-440` sets `vrchat.running = true` for Obelisk's game. **Two Mac checks**: (a) `mac_cover.rs:98-107` drops `seen.shown == Some(false)` whenever `eframe` reports `occluded == false` (`!hidden`); verify whether Cmd+H / other-Space triggers `occluded == true` on macOS. (b) `compact_process_heap()` (`lifecycle.rs:492-493`) is a no-op on Mac; direct macOS 27 experiment proved `malloc_zone_pressure_relief(NULL/zone, 0)` returns `0` and frees **0.00 MB** across 512 B – 1 MB allocations, so adding it would be a placebo (do not add). |
| `.4` | Lighter VR overlay (D3D11 lazy textures, SteamVR calls) | **Does not apply** | `HERE.vr_overlay == false`; Mac uses AppKit `NSPanel` (`desktop_mac`). |
| `.4` | Lower desktop GPU & blur cost (mip pyramid, native density previews, idle Unity page) | **Applies (needs base number)** | Portable wgpu/WGSL (`orbiters-ui/src/blur.rs`, Metal backend). |
| `.4` | Lighter background service (shared scheduler, on-demand capture helper, compressed i18n, event waits) | **Applies (needs base number)** | Portable Rust (`controller/scheduler.rs`). `0.3.15-nightly.14` proved `orbiters-capture worker` sat permanently in tray (`+3.4 MB phys, 3 threads`); verify gone on `3611d63c1`. |
| `.4` | Native WebView lifetime guard | **Does not apply** | Windows PowerShell/WMI WebView2 guard; `HERE.web_pages == false` on Mac. |
| `.4` | Faster desktop overlay (`desktop/mod.rs`: shared D3D11, `PICTURES_HOLD` cap, `IDLE_EVICT`, hidden window eviction) | **Gap on Mac (`desktop_mac`)** | `desktop_mac/mod.rs` **never** calls `crate::worlds::keep_by_default(crate::overlay::PICTURES_HOLD)` (stays at window's 48 MB instead of 12 MB) and **never** runs idle eviction (`IDLE_EVICT` 20s / `IDLE_EVICT_OPT` 2s) when `panels.is_empty()` — `stage.canvas` (font atlas + Retina framebuffer), `stage.worlds`, `recents` images, `Pill`/`Arrow`/`RestRing` stay resident for process lifetime. |
| `.4` | Automatic disk cache cleanup & VR reconstruction guard | **Applies (needs base number)** | Portable Rust. |
| `.5` | Faster animated backgrounds (WGSL rework + `glow_cache`) | **Applies (needs base number)** | Portable wgpu/WGSL (`orbiters-ui/src/background/`). Compare against `0.3.15-nightly.14` 3.005 ms (1280×820) / 3.421 ms (2560×1440). |
| `.5` | Lighter desktop window UI & header blur (`FastGalleyCache`, widget culling, shape-hash skip, smaller pyramid) | **Applies (needs base number)** | Portable egui/wgpu (`orbiters-ui/src/blur.rs`, `app.rs`). |
| `.5` | Single-pass D3D11 overlay sheet renderer & DirectComposition | **Does not apply** | Windows D3D11-only; Mac panels draw via `Software` CPU rasterizer + `CGImageCreate`/`CALayer`. Shared `Panels` list culling & `language::follow` caching apply. |
| `.5` | SIMD software overlay rasterizer (`software.rs`: AVX2/SSE2 + parallel row finishing) | **Gap on Mac (Apple Silicon)** | All 4 hot scanline kernels (`blend_lanes_row`, `alpha_only_1to1_row`, `bilinear_opaque_interior_row`, `bilinear_alpha_only_row`) are `#[cfg(target_arch = "x86_64")]`-only; Apple Silicon falls back to scalar SWAR. In addition, `Panels::on_a_mac()` (`overlay/orbit/mod.rs:889`) leaves `self.stage.canvas.parallel = false`, whereas `desktop_mac` paints every panel and full Retina sheet on CPU. |
| `.6` | Optimized rendering mode (window blur bypass, solid ground, aggressive dwell shedding, 30 Hz overlay pacing) | **Partial gap on Mac (`desktop_mac`)** | Window blur bypass (`blur.rs:54-83`), dwell shedding (`lifecycle.rs:24,33`), and solid overlay ground + immediate closed-panel drop (`desktop_mac/mod.rs:776-780`) apply. **Missing in `desktop_mac/mod.rs`**: `Desk::once` line 1057 ignores `ground::optimized()` (still runs `panel::frame_interval` = 120 Hz on ProMotion, `TURN = 8 ms`, `REST = 33 ms` instead of `OPT_ACTIVE_TURN = 33 ms`, `OPT_IDLE_TURN = 100 ms`), and lacks `IDLE_EVICT_OPT = 2 s`. |
| `.17` | Faster window start, splash screen removed, parallel window spawn & background prewarm | **Applies (partial trace gap)** | Splash removal, parallel early spawn (`service.rs:1551`), and `background::ahead` apply on Mac. DX12-only helpers (`make_device_early`, `expose_only_once`, `keep_compiled_shaders`) are Windows-only (Apple Silicon has 1 Metal GPU + OS Metal binary cache). **Trace gap**: `orbiters-core/src/start_trace.rs:45-48` returns `None` for `process_born()` on macOS (omits dyld/loader time) even though `orbiters-core/src/mac_process.rs:28` already provides `born(pid)`. |
| `.21` | VR idle polling & SteamVR single D3D11 device | **Does not apply** | `HERE.vr_overlay == false` on Mac. |
| `.22` | Shared 8-thread `worlds::pool`, `kept_shown` (`shown-v1` QOI <= 256 MB), Events kept list, 4× world pages | **Applies (needs base number)** | 100% portable Rust (`worlds.rs`, `worlds/kept_shown.rs`). Verify with `lists_bench` once disk is clear. |
| `.24` | Translator memory (M2M100 `lm_parts.rs` sliced decoder) | **Does not apply** | Live translation disabled on Mac (`HERE.reads() == false`); no models installed. |
| `.25` | Server-made photo/cover tiles (`server_tiles.rs`) & batched Worlds cards | **Applies (needs base number)** | 100% portable Rust (`worlds/server_tiles.rs`). |

---

## 3. Bench Scripts Adapted for macOS (Uncommitted in Worktree)

- `scripts/start-bench.py`: added `IS_MAC` path using Python stdlib + `ctypes` (`CoreGraphics` `CGWindowListCopyWindowInfo`, `libSystem` `host_statistics(HOST_CPU_LOAD_INFO)`, `os.kill(pid, 0)`, and `mac_safe_sandbox` to stay within macOS's 104-byte Unix `sun_path` limit). Windows path is untouched behind `if IS_WIN:`. Verified with `python3 -m py_compile`.
- `scripts/memory-bench.py`: added `IS_MAC` path using `proc_pid_rusage(RUSAGE_INFO_V4)` (`ri_phys_footprint` / `ri_resident_size`), `proc_pidinfo(PROC_PIDTASKINFO)` (`pti_threadnum`), `proc_pidpath` + `ps` (handles spaces in `.app` paths), `mac_safe_sandbox`, and defaults `--states` to `tray,home` on Mac. Windows path untouched behind `if IS_WIN:`. Verified on macOS against `0.3.15-nightly.14` and `python3 -m py_compile`.

---

## 4. Planned Next Steps Once Disk Space Is Freed (>12 GiB on `/`)

1. Complete `cargo build --release -p orbiters-desktop --bin orbiters-desktop` on base `3611d63c1` and run all base release measurements (3× median): `--gpu-bench tour --budget-mb 300`, `backgrounds`, `frametime` (Normal & `--optimized`), `live`, `scroll`, `start-bench.py`, `memory-bench.py`, `--idle-frames`, `--idle-service`, `--orbit-lab desk`, `lists_bench`, and `orbiters-ui` software rasterizer bench.
2. Implement and measure (before/after on identical commands + bit-exact tests + adversarial risks):
   - AArch64 NEON SIMD implementations of all 4 scanline blenders in `crates/orbiters-ui/src/software.rs` + exhaustive bit-exact tests vs scalar.
   - `Panels::on_a_mac()` parallel software rasterization (`stage.canvas.set_parallel(true)`) if Retina sheet bench confirms speedup.
   - `desktop_mac` parity: `worlds::keep_by_default(PICTURES_HOLD)`, `IDLE_EVICT` / `IDLE_EVICT_OPT` idle eviction (`panels.evict_idle_caches`, hidden `PanelWindow`s, `Pill`/`Arrow`/`RestRing`), and `ground::optimized()` turn pacing (`OPT_ACTIVE_TURN` / `OPT_IDLE_TURN`).
   - `orbiters-core/src/start_trace.rs` macOS `process_born()` via existing `mac_process::born(std::process::id())`, plus any real Mac start-time or hidden-window shedding gap shown by the base measurements.
3. Run one final `--release` build, collect all AFTER numbers (3× median), run `cargo check --workspace --all-targets`, `cargo check --target x86_64-pc-windows-gnu -p orbiters-desktop --tests`, and crate tests, commit small clean commits on `mac/b1221-perf`, and push to `origin`.
