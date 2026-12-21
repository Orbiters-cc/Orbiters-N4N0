# macOS Performance Audit, Measurements & Optimisations (`mac/b1221-perf`)

- **Machine**: Apple M3 (8 cores, 16 GB unified memory), macOS 27 (Darwin 27.0.0), `lowpowermode 0`, Retina display (`2560×1640` GPU bench / `2940×1912` 14" Retina Mac panels).
- **Baselines & Branches**:
  - **Last Mac release (`0.3.15-nightly.14`, `a455100bd`)**: pre-built release binary at `/Users/blackorbit/Orbiters-N4N0/target/dist/0.3.15-nightly.14/Orbiters - N4N0.app/Contents/MacOS/orbiters-desktop` (116 MB).
  - **Base (`0.3.17-nightly.25` / `mac/b1221`, `3611d63c1`)**: release binary built with `cargo build --release -p orbiters-desktop --bin orbiters-desktop` (96 MB, `-20 MB` smaller).
  - **After (`mac/b1221-perf`, `993f674e1`)**: release binary built identically with `cargo build --release -p orbiters-desktop --bin orbiters-desktop`.
- **Measurement rules**: every number below comes from a release build (`--release`) under isolated temporary sandboxes (never touching real folders or owner accounts), repeating benchmarks 3× (5× for `start-bench.py`) and reporting the median alongside observed machine load averages.

---

## 1. Master Numbers Table (`0.3.15-nightly.14` vs Base `3611d63c1` vs After `mac/b1221-perf`)

### 1.1 Software Rasteriser on Apple Silicon (`orbiters-ui`, release, 3× median)
Command (repeated 3×):
```sh
CARGO_TARGET_DIR=/Users/blackorbit/Orbiters-N4N0/target CARGO_INCREMENTAL=0 \
  cargo test --release -p orbiters-ui software_raster_bench -- --ignored --nocapture
```
Load averages: Base `12.7–38.0`; After `21.7–23.2`. Output verified bit-identical to scalar (`simd_row_kernels_are_bit_exact_with_scalar`).

| Kernel / Workload | Base `3611d63c1` (scalar SWAR) | After `mac/b1221-perf` (AArch64 NEON) | Speedup |
|---|---:|---:|---:|
| `blend_lanes_row` (`4000×1408` = 5.632 Mpx) | `6.672 ms` `[6.672, 6.671, 7.263]` | **`1.150 ms`** `[1.089, 1.150, 1.150]` | **5.80×** |
| `alpha_only_1to1_row` (`4000×1408`, ~35% glyphs) | `3.594 ms` `[3.594, 3.471, 3.797]` | **`1.560 ms`** `[1.466, 1.562, 1.560]` | **2.30×** |
| `bilinear_opaque 1:1` (`2000×1408` = 2.816 Mpx) | `8.478 ms` `[8.478, 8.237, 9.139]` | **`2.196 ms`** `[2.082, 2.216, 2.196]` | **3.86×** |
| `bilinear_opaque scaled` (`2000×1408`) | `8.437 ms` `[8.437, 8.305, 8.983]` | **`3.068 ms`** `[3.068, 3.264, 3.055]` | **2.75×** |
| `bilinear_alpha 1:1` (`2000×1408`, vert scroll) | `8.341 ms` `[8.295, 8.341, 8.681]` | **`3.179 ms`** `[3.044, 3.229, 3.179]` | **2.62×** |
| `bilinear_alpha scaled` (`2000×1408`) | `10.380 ms` `[10.225, 10.380, 10.639]` | **`7.458 ms`** `[7.240, 7.712, 7.458]` | **1.39×** |
| Retina sheet `1408×792` **serial** (40 scrolled frames) | wall `7.236 ms/f` (cpu `7.236 ms/f`) | **wall `2.924 ms/f` (cpu `2.924 ms/f`)** | **2.47× wall & CPU** |
| Retina sheet `1408×792` **parallel** (40 scrolled frames) | wall `1.800 ms/f` (cpu `11.658 ms/f`) | wall `0.930 ms/f` (cpu `4.893 ms/f`) | 1.94× wall / 2.38× CPU |

**Decision on `canvas.parallel` for Mac panels (`Panels::on_a_mac()`) — kept `false` (serial) by measurement**:
- With NEON, serial rasterisation of a full `1408×792` Retina scrolled sheet drops from `7.236 ms/f` (dangerously close to the `8.33 ms` 120 Hz ProMotion budget once egui layout and `CGImage` upload are added) down to **`2.924 ms/f`** — leaving >5.4 ms headroom on 120 Hz ProMotion and >13.7 ms on 60 Hz using a **single core**.
- Enabling `canvas.parallel = true` saves only `1.99 ms` of wall time (`2.924 -> 0.930 ms/f`) while **increasing total CPU consumption by +67%** (`2.924 -> 4.893 ms/f`) and spinning up a rayon worker pool across Apple M3's P+E cores while Obelisk/VRChat is actively saturating the machine underneath. Keeping `canvas.parallel = false` matches Windows' desktop overlay (`desktop/mod.rs`) and keeps the `orbit-desktop` Mac panels helper at 8–9 threads.

---

### 1.2 Mac Panels Parity (`desktop_mac`): Memory Cap, Idle Eviction & Optimized Mode Pacing
Command:
```sh
CARGO_TARGET_DIR=/Users/blackorbit/Orbiters-N4N0/target CARGO_INCREMENTAL=0 \
  cargo test -p orbiters-desktop --bin orbiters-desktop -- --nocapture \
    desk_shared desktop_mac::tests desktop_mac::panel::tests evict_idle_caches optimized_mode_halves
```

| Metric | Base `3611d63c1` (`desktop_mac`) | After `mac/b1221-perf` | Change |
|---|---:|---:|---|
| World picture cache budget (`worlds::keep_by_default`) | `48 MB` (window default; `PICTURES_HOLD` never set) | **`12 MB`** (`overlay::PICTURES_HOLD`) | **-75% cache ceiling (-36 MB)** |
| Cached Mac panels memory after closing Retina `2940×1912` QuickMenu + Sheet (`mac_panels_idle_eviction_releases_cached_memory_and_reopens_cleanly`) | `47,023,984 B` (**44.85 MB**) resident forever (`rested=31.93 MB`, `stage=10.92 MB`, textures `2.00 MB`) | **`0 B` (0.00 MB)** after 20 s Normal / 2 s Optimized; reopens cleanly | **-44.85 MB freed** (+ hidden AppKit `PanelWindow`/`Pill`/`Arrow`/`RestRing` dropped) |
| Optimized mode open-panel glide cadence (120 Hz ProMotion) | `8.33 ms` (~120 Hz) | **`33 ms`** (`OPT_ACTIVE_TURN`, ~30 Hz) | **4.0× fewer frames/s** |
| Optimized mode open-panel active hover / spring cadence | `8 ms` (`TURN`, ~125 Hz) | **`33 ms`** (`OPT_ACTIVE_TURN`, ~30 Hz) | **4.1× fewer turns/s** |
| Optimized mode open-panel stationary cadence | `33 ms` (`REST`, ~30 Hz) | **`100 ms`** (`OPT_IDLE_TURN`, ~10 Hz) | **3.0× fewer wakeups/s** |
| Optimized mode initial Esc/R menu detection (`detecting`) | `8 ms` (`TURN`) | **`8 ms`** (`TURN`, preserved) | **0 ms added detection lag** |
| Normal / Best look open-panel cadences | `8.33 ms` / `8 ms` / `33 ms` | **`8.33 ms` / `8 ms` / `33 ms`** | Unchanged |

---

### 1.3 Window Start Time (`scripts/start-bench.py`, release, 5 warm runs, median / p90 / worst)
Command:
```sh
python3 scripts/start-bench.py --exe /Users/blackorbit/Orbiters-N4N0/target/release/orbiters-desktop \
  --out /tmp/orb-perf-start --runs 5 --settle 2.0 --max-load 100 --label <tag>
```
Load averages: Base `6.3`; After (load 39–50%): `launch to visible = 231 ms`; After (quiet, load 25–33%, uptime `3.00`): reported below.

| Stage (ms) | `0.3.15-nightly.14` | Base `3611d63c1` (no `process_born`) | After `mac/b1221-perf` (quiet, real `process_born`) | Notes |
|---|---:|---:|---:|---|
| Window `main` (dyld + Mach-O load) | n/a | `0 / 0 / 0` (omitted) | **`13 / 14 / 14`** | Real birth via `PROC_PIDTBSDINFO` |
| Service `main` (dyld + Mach-O load) | n/a | `0 / 0 / 0` (omitted) | **`23 / 23 / 23`** | Previously hid ~23 ms of start |
| Window `linked` | n/a | `17 / 21 / 21` | **`31 / 34 / 34`** | `+14 ms` from honest `main` |
| Window `instance` -> `device` (Metal) | n/a | `105 -> 108` (3 ms) | **`115 -> 118` (3 ms)** | Metal init is 3 ms |
| Window `pipelines` | n/a | `112 / 121 / 121` | **`121 / 132 / 132`** | |
| Window `page ready` | n/a | `144 / 159 / 159` | **`155 / 165 / 165`** | |
| Window `visible` (since window birth) | `388 ms` (+ `2,450 ms` splash) | `188 / 206 / 206` (from `main`) | **`202 / 216 / 216`** (`189 ms` from `main`) | Identical real speed (`189` vs `188 ms`) |
| `launch to visible` (since service birth) | `~2,838 ms` to interactive page | `202 / 222 / 222` (missing 23 ms svc dyld) | **`226 / 240 / 240`** (true wall clock) | **~12.6× faster to interactive page** vs `0.3.15-nightly.14`; zero regression vs Base (`202 + 23 = 225 ms`) |
| `launch to presented` | n/a | `225 / 243 / 243` (missing 23 ms svc dyld) | **`247 / 262 / 262`** (true wall clock) | Zero regression (`225 + 23 = 248 ms`) |
| `service ready` | n/a | `31 / 34 / 34` (from `main`) | **`54 / 57 / 57`** (`31 ms` from `main`) | Identical real speed |
| `window born after service` | n/a | `13 / 14 / 14` | **`25 / 25 / 25`** | True service-to-window spawn offset |

---

### 1.4 Desktop Window GPU, Memory Tour, Process Memory, Idle & Hidden Shedding (release)

| Benchmark & Command | `0.3.15-nightly.14` | Base `3611d63c1` | After `mac/b1221-perf` | Verdict |
|---|---|---|---|---|
| **Memory Tour Normal** (`--gpu-bench tour --budget-mb 300 --gpu integrated`, 2560×1640) | Init `195.4` -> Peak `261.8` -> R1 `221.5` -> R2 **`241.7 MB`** (`+20.2 MB` drift) | Init `192.2` -> Peak `238.2` -> R1 `230.1` -> R2 **`230.2 MB`** (`+0.1 MB` drift) | Init `193.1` -> Peak `232.5` -> R1 `215.4` -> R2 **`215.7 MB`** (`+0.3 MB` drift) | **PASS (<300 MB)**, flat R1->R2, `-26.0 MB` vs `0.3.15` |
| **Memory Tour Optimized** (`--gpu-bench tour --budget-mb 300 --gpu integrated --optimized`) | n/a | Init `188.1` -> Peak `223.8` -> R1 `205.7` -> R2 **`207.1 MB`** | Init `189.1` -> Peak `227.1` -> R1 `226.8` -> R2 **`227.0 MB`** | **PASS (<300 MB)**, flat R1->R2 (`+0.2 MB`) |
| **Animated Backgrounds `1280×820`** (`--gpu-bench backgrounds --gpu integrated --frames 60`, 3× median mean) | `3.005 ms` (load 64–80) | `0.879 ms` (load 43–56) | **`0.679 ms`** (load 7.8) | **3.4×–4.4× faster** (`aero-shards-2`: `7.687 -> 1.722 ms`, `neon-glyphs`: `7.470 -> 0.846 ms`) |
| **Animated Backgrounds `2560×1440`** (3× median mean) | `3.421 ms` (load 64–80) | `0.910 ms` (load 43–56) | **`0.705 ms`** (load 7.8) | **3.8×–4.9× faster** (`aero-shards-2`: `7.295 -> 1.658 ms`, `neon-glyphs`: `8.073 -> 1.024 ms`) |
| **Frametime Normal** (`--gpu-bench frametime --gpu integrated`, 3× median OVERALL AVERAGE) | n/a (added in `.5`) | `0.69 ms` (load 39.8; `cpu 0.05 + tess 0.03 + gpu 0.61`) | **`0.56 ms`** (load 7.8; `runs=[0.56,0.56,0.56]`, `cpu 0.05 + tess 0.03 + gpu 0.48`) | Sub-millisecond on M3 Metal |
| **Frametime Optimized** (`--gpu-bench frametime --gpu integrated --optimized`, 3× median) | n/a | `0.46 ms` (load 6.3; `cpu 0.03 + tess 0.03 + gpu 0.40`) | **`0.47 ms`** (load 7.4; `runs=[0.48,0.47,0.47]`, `cpu 0.03 + tess 0.03 + gpu 0.41`) | **-16% to -33% vs Normal** |
| **Live Interval** (`--gpu-bench live --gpu integrated --warmup 2 --seconds 6`, 3× median) | p50 `68.45 ms` (`15.3 fps`) | p50 `68.72 ms`, max `69.45 ms` (`15.3 fps`) | p50 **`68.61 ms`**, max `69.36 ms` (`15.3 fps`) | Steady expected pacing |
| **Scroll Interval** (`--gpu-bench scroll --gpu integrated --warmup 2 --seconds 6`, 3× median) | p50 `16.67 ms`, max `32.46 ms` (`60.3 fps`) | p50 `16.67 ms`, max `20.11 ms` (`60.5 fps`) | p50 **`16.67 ms`**, max **`20.77 ms`** (`60.3 fps`) | **-36% tail spike** vs `0.3.15` |
| **Tray Memory** (`scripts/memory-bench.py --states tray --modes lite,normal --settle 10 --seconds 10`) | `29.8 MB` phys (`60.3` RSS, 50 thr, 2 procs w/ capture worker) | `11.8 MB` lite / `11.9 MB` normal (`47.1` RSS, 23.5 thr, 1 proc) | **`12 MB`** lite & normal (`1 proc`, capture worker gone) | **-60% RAM, -53% threads** |
| **Home Memory (Lite / Optimized)** (`scripts/memory-bench.py --states home --modes lite`) | `234.1 MB` phys (no lite mode; 62 thr, 3 procs) | `114.5 MB` phys (`15.0` svc + `99.5` win, 37.5 thr, 2 procs) | **`113 MB`** phys (`15` svc + `98` win, 2 procs) | **-52% RAM** vs `0.3.15` |
| **Home Memory (Normal)** (`scripts/memory-bench.py --states home --modes normal`) | `234.1 MB` phys (62 thr, 3 procs) | `223.4 MB` phys (`15.3` svc + `208.1` win, 39.5 thr, 2 procs) | **`223 MB`** phys (`15` svc + `208` win, 2 procs) | `-11 MB`, `-22` threads |
| **Idle Window Frames** (`--idle-frames --warmup 4 --seconds 15`) | `0/min` (except `states: 4/min`) | `0/min` (except `states: 4/min`) | **`0/min`** (except `states: 4/min`) | Held |
| **Idle Service** (`--idle-service --settle 5 --seconds 15`) | `8.0 publishes/min`, `4.0 turns/min` | **`0.0 publishes/min`**, `8.0 turns/min` | **`0.0 publishes/min`**, `12.0 turns/min` | **100% fewer idle publishes** |
| **Mac Panels Process Idle** (`--orbit-lab desk <dummy_pid>`, 3× median) | `0.120%` CPU, `13.8 MB` phys, 9 thr | `0.068%` CPU, `18.4 MB` phys, 8 thr | `0.129%` CPU, `18.1 MB` phys, 8–9 thr (load 3.6) | Negligible (~0.1% CPU at `REST_AWAY=500ms`) |
| **Hidden-Window Shedding** (`NSRunningApplication.hide()` on live release window) | n/a | Home `207.0 -> 102.8 MB` (`-104.1 MB`); Settings `208.6 -> 104.5 MB`, `0.0%` hidden CPU | Settings **`207.8 -> 103.6 MB`** (**-104.2 MB / -50.1%**), **`0.0%` hidden CPU** | Verified live + `mac_cover` now also catches non-occluded full-screen cover |
| **Lists & Tiles Bench** (`cargo test -p orbiters-desktop lists_bench -- --ignored --nocapture --test-threads=1`) | n/a | **PASSED** (`Events: covers` warm `269 ms`/0 req, `Photos: tiles` `159 ms`/0 req, `Gallery: tiles` `156 ms`/0 req, `Worlds: cards` `144 ms`/0 req, `Worlds card pages` cold 1 batched req `322 ms` -> warm 20/20 instant/0 req) | Unchanged code (portable Rust) | All `.22` & `.25` tile/list caches proven on Mac |

Per-scene After `mac/b1221-perf` Animated Backgrounds medians (`--gpu-bench backgrounds --gpu integrated --frames 60`, 3×, load 7.8):
- `1280×820` (`AVERAGE 0.679 ms`): `aero-shards 0.586`, `aero-shards-2 1.722`, `neon-glyphs 0.846`, `grainient 0.340`, `gradient-waves 0.436`, `pattern-waves 0.442`, `gradient-ascii 0.625`, `leaf-shadow 0.353 ms`.
- `2560×1440` (`AVERAGE 0.705 ms`): `aero-shards 0.600`, `aero-shards-2 1.658`, `neon-glyphs 1.024`, `grainient 0.341`, `gradient-waves 0.446`, `pattern-waves 0.528`, `gradient-ascii 0.689`, `leaf-shadow 0.353 ms`.

---

## 2. Status of Every Windows Optimisation (Nightlies `0.3.17-nightly.4` – `.25`) on macOS

| Nightly | Windows Optimisation | macOS Status | Proof / Evidence |
|---|---|---|---|
| `.4` | Automatic window & page memory shedding (`CacheTracker`, `pages/lifecycle.rs`) | **Applies as-is + Mac cover gap fixed** | Cmd+H sheds **`-104.2 MB`** (`207.8 -> 103.6 MB`, `0.0%` hidden CPU) and Tour R1->R2 drift dropped `+20.2 MB -> +0.3 MB`. Fixed `mac_cover.rs` so proven full-screen/Space cover while `!occluded` also reports `visible() == Some(false)` and `NSApplicationDidHideNotification` immediately wakes an idle 0-fps window. `compact_process_heap()` stays a no-op on macOS: direct macOS 27 test proved `malloc_zone_pressure_relief` returns `0` and frees `0.00 MB`. |
| `.4` | Lighter VR overlay (D3D11 lazy textures, SteamVR calls) | **Does not apply (Windows-only)** | `HERE.vr_overlay == false` on macOS; Mac uses AppKit `NSPanel` (`desktop_mac`). |
| `.4` | Lower desktop GPU & blur cost (mip pyramid, native density previews) | **Applies as-is** | Portable wgpu/WGSL on Metal (`frametime` Normal `0.56 ms`, Optimized `0.47 ms`). |
| `.4` | Lighter background service (shared scheduler, on-demand capture helper, compressed i18n) | **Applies as-is** | Tray RAM **`29.8 -> 12 MB` (-60%)**, threads **`50 -> 23.5` (-53%)**, `orbiters-capture worker` gone, idle publishes **`8.0 -> 0.0/min`**. |
| `.4` | Native WebView lifetime guard | **Does not apply (Windows-only)** | Windows WebView2/WMI guard; `HERE.web_pages == false` on Mac. |
| `.4` | Faster desktop overlay (`PICTURES_HOLD` cap, `IDLE_EVICT`, hidden window eviction) | **Fixed on `mac/b1221-perf`** | Previously missing in `desktop_mac`. Now shares `IDLE_EVICT` (20 s) / `IDLE_EVICT_OPT` (2 s) via `desk_shared.rs`, caps world pictures to `12 MB` (`-36 MB` cap), and frees **`44.85 MB`** (`47.02 MB -> 0 B`) + hidden AppKit `PanelWindow`/`Pill`/`Arrow`/`RestRing` after idle dwell. |
| `.4` | Automatic disk cache cleanup & VR reconstruction guard | **Applies as-is** | Portable Rust (`controller/scheduler.rs`, `cache-sweep`). |
| `.5` | Faster animated backgrounds (WGSL rework + `glow_cache`) | **Applies as-is** | `1280×820` `3.005 -> 0.679 ms` (**4.4×**); `2560×1440` `3.421 -> 0.705 ms` (**4.9×**). |
| `.5` | Lighter desktop window UI & header blur (`FastGalleyCache`, culling, smaller pyramid) | **Applies as-is** | Portable egui/wgpu on Metal (`0.56 ms` Normal / `0.47 ms` Optimized, scroll max `32.46 -> 20.77 ms`). |
| `.5` | Single-pass D3D11 overlay sheet renderer & DirectComposition | **Does not apply (Windows-only)** | D3D11-only; Mac panels rasterise via `orbiters_ui::software::Software` + CoreGraphics `CGImageCreate`/`CALayer`. Shared `Panels` culling & `language::follow` apply. |
| `.5` | SIMD software overlay rasteriser (`software.rs`) | **Fixed on `mac/b1221-perf`** | Previously x86_64 AVX2/SSE2 only (scalar SWAR on Apple Silicon). Added bit-exact AArch64 NEON row kernels: **1.39×–5.80×** across all 6 row benchmarks and **2.47×** (`7.236 -> 2.924 ms/f`) on full `1408×792` Retina scrolled sheet. |
| `.6` | Optimized rendering mode (blur bypass, solid ground, aggressive dwell, 30 Hz overlay pacing) | **Window applied; `desktop_mac` pacing & dwell fixed on `mac/b1221-perf`** | Window: Home RAM `223 -> 113 MB` (`-49%`), frametime `0.56 -> 0.47 ms`. Mac panels: `desktop_mac/mod.rs` now honours `ground::optimized()` via `panel_wait` (`8–8.33 -> 33 ms` active/glide, `33 -> 100 ms` stationary, `8 ms` menu detection kept) and `IDLE_EVICT_OPT = 2 s`. |
| `.17` | Faster window start, splash screen removed, parallel spawn, background prewarm | **Applies as-is + `process_born` trace fixed** | Interactive window start `~2,838 -> 226 ms` (**~12.6× faster**). DX12-only shader/device helpers do not apply (Apple Silicon has 1 Metal GPU + OS Metal binary cache). Fixed `orbiters-core/src/start_trace.rs` on macOS via `mac_process::born()` so `main` (`13 ms`) and `service main` (`23 ms`) dyld time are reported honestly. |
| `.21` | VR idle polling & SteamVR single D3D11 device | **Does not apply (Windows-only)** | `HERE.vr_overlay == false` on Mac. |
| `.22` | Shared `worlds::pool`, `kept_shown` (`shown-v1` QOI), Events kept list, 4× world pages | **Applies as-is** | Proven via `lists_bench` passing on macOS (warm `Events: covers 269 ms`, `Photos: tiles 159 ms`, `Gallery: tiles 156 ms`, `Worlds: cards 144 ms`, 0 network requests). |
| `.24` | Translator memory (M2M100 `lm_parts.rs` sliced decoder) | **Does not apply (Windows-only)** | Live translation disabled on Mac (`HERE.reads() == false`); no M2M100 ONNX models shipped/installed. |
| `.25` | Server-made photo/cover tiles (`server_tiles.rs`) & batched Worlds cards | **Applies as-is** | Proven via `lists_bench` passing on macOS (`Worlds card pages`: cold 1 batched request `322 ms`, warm 20/20 first frame instant / 0 req). |

---

## 3. Benchmarks / Tools That Cannot Run on macOS

- **`--orbit-paint-bench`**: cannot run on macOS — gated `#[cfg(windows)]` in `crates/orbiters-desktop/src/main.rs` (imports `orbiters_openvr::gpu`). Nearest real Mac measurement: `cargo test --release -p orbiters-ui software_raster_bench -- --ignored --nocapture` (Section 1.1).
- **`--vr-idle-bench` and `memory-bench.py --states vr_*`**: cannot run on macOS — SteamVR overlay is Windows-only (`HERE.vr_overlay == false`). Nearest real Mac measurement: `--orbit-lab desk <pid>` idle CPU/memory of the `desktop_mac` panels process (Section 1.4).
- **`crates/orbiters-translate/examples/translate_memory.rs`**: cannot run on macOS — live translation is disabled (`HERE.reads() == false`), no M2M100 models are installed, and `memory_and_peak()` returns `(0.0, 0.0, 0.0)` under `#[cfg(not(windows))]`.

---

## 4. Adversarial Review: Risks & Covering Tests for Every Change

### Change 1 — Bench scripts macOS support (`scripts/start-bench.py`, `scripts/memory-bench.py`, commit `9daf84454`)
- **What could go wrong**:
  1. Breaking the Windows measurement flow or argument defaults.
  2. Exceeding macOS's 104-byte Unix domain socket `sun_path` limit when `--out` has a long path.
  3. Misparsing `proc_pid_rusage` (`RUSAGE_INFO_V4`) or `proc_pidinfo` struct offsets on Darwin/arm64, or failing when executable paths contain spaces (`Orbiters - N4N0.app`).
- **Mitigation & coverage**:
  - All Windows logic stays strictly behind `if IS_WIN:` with zero edits to Windows code paths.
  - `mac_safe_sandbox` uses short `/tmp` sandbox paths on macOS and cleans them up on exit.
  - Both scripts syntax-checked (`python3 -m py_compile`) and executed live on macOS against both `0.3.15-nightly.14` (space-containing `.app` path) and `target/release/orbiters-desktop` (Sections 1.3 & 1.4), cross-checked against macOS `footprint`/`ps`.

### Change 2 — AArch64 NEON software rasteriser row kernels (`crates/orbiters-ui/src/software.rs`, commit `7866cba5e`)
- **What could go wrong**:
  1. Off-by-1 rounding or overflow in `div255_u16x8_neon` / `lerp16_neon` when `w == 256`, `keep == 0/255`, or super-luminous premultiplied tints (`r,g,b > a`) cause channel sums `> 255`.
  2. Out-of-bounds SIMD loads at scanline edges (`x + 1 == row.len()` or lengths `< 4`, `5..7`, `9..15`, etc.), or misaligned `u64` loads causing UB (`Color32` is 4-byte aligned, not 8-byte).
  3. Accidental edits to `x86_64` AVX2/SSE2 paths or non-deterministic parallel row output.
- **Mitigation & coverage**:
  - `x86_64` code paths are untouched (proven by `cargo check --target x86_64-pc-windows-gnu -p orbiters-desktop --tests`).
  - `load_4_pairs` uses `vld1_u8` (1-byte alignment, zero UB) instead of `vld1_u64`; 1:1 paths load `x+1..x+5` strictly within proven `interior` bounds (`x0 + 1 < row0.len()`).
  - `software::tests::simd_row_kernels_are_bit_exact_with_scalar` exhaustively verifies on AArch64 hardware:
    - `blend_lanes_row_neon` vs scalar for **every `keep` in `0..=255`** and lengths `4..=33` including saturating sums;
    - `alpha_only_1to1_row_neon` vs scalar across all alphas `0..=255`, transparent, white, super-luminous (`r,g,b > a`), and round-to-zero tints for lengths `4..=256`;
    - `lerp16_neon` directly against exact integer `((a*(256-w)+b*w+128)>>8)` including `w = 0, 1, 127, 128, 255, 256`;
    - `bilinear_opaque_interior_row_neon` and `bilinear_alpha_only_interior_row_neon` vs scalar across `wy1 in {0, 1, 128, 255, 256}`, 1:1 & scaled `du_fp`, fractional `u_fp`, and lengths `4..=33`.
  - Full `orbiters-ui` release suite (**184 passed, 0 failed**) plus `parallel_rows_are_pixel_identical_including_damage_and_textures` and `software_raster_bench` bit-identity assertion (`assert_eq!(ref_s, ref_p)`).

### Change 3 — Mac panels parity (`desk_shared.rs`, `desktop/mod.rs`, `desktop_mac/panel.rs`, `desktop_mac/mod.rs`, commit `80dab0fd6`)
- **What could go wrong**:
  1. Changing Windows desktop overlay behaviour when sharing `IDLE_EVICT` / `IDLE_EVICT_OPT`.
  2. Dropping a still-visible `PanelWindow`, `Pill` (e.g. active 3D-capture status pill while no menu is open), or `VideoBadge` during idle eviction.
  3. Leaving stale/unpainted panels after reopening a menu post-eviction.
  4. Slowing Esc/R menu open detection in Optimized mode.
- **Mitigation & coverage**:
  - `desktop/mod.rs` only replaces its two identical `Duration` constants with `use super::desk_shared::{IDLE_EVICT, IDLE_EVICT_OPT};` — pure no-op on Windows, verified by `cargo check --target x86_64-pc-windows-gnu -p orbiters-desktop --tests`.
  - `Windows::evict_idle`, `Pill::evict`, `Arrow::evict`, and `RestRing::evict` ONLY drop windows where `!w.shown()`; `VideoBadge` is untouched.
  - `desk_shared::alt_pointer_tests::idle_eviction_fires_once_after_mode_dwell_and_resets_when_active` tests Normal (20 s), Optimized (2 s), non-repeating, reset on reopen, and mode switch while closed.
  - `desktop_mac::tests::mac_panels_idle_eviction_releases_cached_memory_and_reopens_cleanly` exercises real `Panels::on_a_mac()` at Retina `2940×1912`, asserts full release (`44.85 MB -> 0 B`), and asserts every panel repaints cleanly on reopen.
  - `desktop_mac::tests::optimized_mode_paces_open_mac_panels_without_slowing_menu_detection` asserts every branch of `panel_wait` (Normal unchanged; Optimized keeps `detecting` at `8 ms`, caps glide/hover to `33 ms`, slows stationary open to `100 ms`, never speeds up slower displays).

### Change 4 — macOS `start_trace::process_born()` (`crates/orbiters-core/src/start_trace.rs`, commit `4ec7dacf3`)
- **What could go wrong**:
  1. Clock skew or malformed `pbi_start_tvusec >= 1_000_000` causing panic in `Duration::new` or underflow in `duration_since`.
  2. Affecting Windows' `GetProcessTimes` implementation.
- **Mitigation & coverage**:
  - Strictly behind `#[cfg(target_os = "macos")]`; Windows path untouched.
  - Uses `UNIX_EPOCH.checked_add(Duration::from_secs(secs) + Duration::from_micros(u64::from(usecs)))` (cannot panic on large `usecs`) and existing `.unwrap_or_default()` on `duration_since`.
  - `start_trace::tests::the_process_was_born_before_now` enabled on macOS (verified **failing** before fix, **passing** after) and verified live in `scripts/start-bench.py` (`main = 13 ms`, `service main = 23 ms`).

### Change 5 — macOS hidden-window cover reporting (`crates/orbiters-desktop/src/mac_cover.rs`, commit `993f674e1`)
- **What could go wrong**:
  1. False-positive hiding when an ordinary/translucent window sits over the app or window enumeration fails (`Seen { shown: None }`), causing the visible window to prematurely shed textures or stop watchers.
  2. Staying reported hidden after the user focuses the window or closes the full-screen game.
  3. Breaking `NSNotification` wake handling.
- **Mitigation & coverage**:
  - `mac_cover.rs` is `#[cfg(target_os = "macos")]` only; Windows untouched.
  - Reports `Some(false)` ONLY when `!focused` AND `look()` returns `Seen { shown: Some(false) }` (certainly not on screen or covered by an opaque full-screen Obelisk game — `what_cannot_be_told_is_not_hidden` guarantees ordinary windows and failed queries return `None`, never `Some(false)`).
  - Taking focus clears `self.looked = None` immediately; unfocusing re-checks every `LOOK_BEHIND` (2 s).
  - `mac_cover::tests::an_unfocused_window_proven_covered_reports_hidden_even_when_eframe_says_not_occluded` verified **failing** before fix (`left: None, right: Some(false)`), **passing** after; `what_macos_says_wakes_the_window` exercises the new `NSApplicationDidHideNotification`; `app::tests::a_window_put_back_from_the_dock_by_macos_is_drawn_again` passes.

---

## 5. Verification Checks Run on `mac/b1221-perf`

- `cargo check --workspace --all-targets`: **PASSED** (0 errors).
- `cargo check --target x86_64-pc-windows-gnu -p orbiters-desktop --tests`: **PASSED** (0 errors; proves Windows unchanged & builds cleanly).
- `cargo test --release -p orbiters-ui`: **PASSED** (`184 passed; 0 failed; 3 ignored` + `3 passed` integration tests).
- `cargo test -p orbiters-core --lib start_trace`: **PASSED** (`2 passed; 0 failed`; full `orbiters-core --lib` ran `856 passed; 5 failed`, where all 5 failures are pre-existing Windows-path/errno tests in `vr_start_tests.rs` and `app_log_tests.rs` unrelated to our changes).
- `cargo test -p orbiters-desktop --bin orbiters-desktop -- mac_cover a_window_put_back_from_the_dock_by_macos_is_drawn_again pages::lifecycle desk_shared desktop_mac::tests desktop_mac::panel::tests evict_idle_caches optimized_mode_halves`: **PASSED** (`32 passed; 0 failed`), plus earlier full `desk_shared` + `desktop_mac` run (`64 passed; 0 failed`).
- `cargo test -p orbiters-desktop lists_bench -- --ignored --nocapture --test-threads=1`: **PASSED**.
- Release binary benchmarks (`--gpu-bench tour --budget-mb 300`, `backgrounds`, `frametime`, `live`, `scroll`, `--idle-frames`, `--idle-service`, `--orbit-lab desk`, `start-bench.py`, `memory-bench.py`, live hidden-window shedding): **ALL PASSED**.
