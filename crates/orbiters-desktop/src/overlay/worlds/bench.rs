//! `orbiters-desktop --world-bench <out> --picture <name>=<capture> [...]`: what a frame of a 3D picture shown in the overlay costs the GPU, pass by
//! pass, without a headset (batch 1229 M). One table, the same command after every change.
//!
//! A frame is a batch (PLAN E1): one wide view per eye, resampled into the faces it covers and copied into the textures SteamVR shows, or a new
//! cube's six faces. Each batch's passes are timed with GPU timestamps on the overlay's own renderer (`render::device_with`, `FaceRenderer::time_batches`):
//! project, scan, duplicate, sort, ranges, forward, sky composite, present, resample, copy.
//!
//! A sibling of `--world-view` (the overlay's other offline harness: pictures and PSNRs), not of `--gpu-bench`, which measures the window's pages on
//! the window's device: the splats here go through the overlay's device, its batches and its pacer, as in the headset.
//!
//! Scenes: each `--picture` (a session folder, a PC tree or a `.splat`), shown small (the default, "Small here": its floaters gone, sorted around
//! its subject, transparent around it) and around the person, under four head paths of `--seconds` each:
//! - `still`: a head that does not move. In use nothing is drawn then; the bench draws a batch a rate interval anyway, to say what one costs.
//! - `orbit`: a slow sway, the eyes on a 20 cm circle at about 9 cm/s, looking at the picture.
//! - `turn`: fast head turns, ±70 degrees at 0.83 Hz (about 370 degrees a second at the middle).
//! - `walk`: walking through, ±1 m at 1 m/s: new cubes when the eyes leave the cube's reach.
//!
//! Batches are admitted as the overlay does (`pacing::translation_due`, [`view::TURNED`], the quality's rate cap, one in flight, the pacer),
//! drawn and waited for. Out: `bench.json` (every scene, every batch's passes) and `table.md`.
//!
//! Options: `--quality light|balanced|sharp`, `--seconds <s>` (6), `--runs <n>` (1: each scene again, the spread of their medians said), `--modes
//! small,around`, `--paths still,orbit,turn,walk`, `--tangents index|quest` (Index-like, as `--world-view`, or Quest Pro-like as the overlay's log
//! has them). For the E5 probe: `--gpu-priority idle|below|normal|above` (the process's GPU scheduling class, D3DKMT) and `--vulkan` / `--vulkan-low`
//! (the same renderer on Vulkan, its queue at LOW global priority).
//!
//! `--shots <dir>` (batch 1229, kernels): the replayed run of each scene writes both eyes' wide views as PNGs, the first wide batch of a still
//! head and the five wide batches drawn from 0.5 s on of a moving one, named `<picture>-<mode>-<path>-<batch>-<eye>.png`: the same head
//! positions from any build, for pictures before and after a change to be compared texel by texel.

use super::catalog::{self, Capture};
use super::pacing::{self, Kind, Pacer};
use super::render::{self, FaceRenderer};
use super::shots::{self, round2};
use super::stereo::{self, Cube, Placement, PlayCamera, Small, V3};
use super::view::{self, Job, Quality, Work, HALF_M, MARGIN, REACH_M, WIDE_MARGIN};
use anyhow::{bail, Context as _};
use eframe::wgpu;
use orbiters_openvr::Matrix34;
use orbiters_reconstruct::gpu::PassTimes;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A Quest Pro-like headset's left eye (tangents from the overlay's own log: left, right, top, bottom).
const QUEST_LEFT: [f32; 4] = [-1.376, 0.839, -1.376, 0.900];
/// The sections of a batch, in the table's order.
const PASSES: [&str; 10] = ["project", "scan", "duplicate", "sort", "ranges", "forward", "sky composite", "present", "resample", "copy"];
const PATHS: [&str; 4] = ["still", "orbit", "turn", "walk"];
const MODES: [&str; 2] = ["small", "around"];
/// Poses a simulated second on a replayed path.
const REPLAY_HZ: f32 = 30.0;
const START: Matrix34 = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 1.62], [0.0, 0.0, 1.0, 0.0]] };

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let out = PathBuf::from(args.first().context("--world-bench <out> --picture <name>=<capture> ...")?);
    std::fs::create_dir_all(&out)?;
    let option = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str);
    let list = |name: &str, all: &[&'static str]| -> Vec<&'static str> {
        match option(name) {
            Some(v) => all.iter().copied().filter(|a| v.split(',').any(|w| w == *a)).collect(),
            None => all.to_vec(),
        }
    };
    let pictures: Vec<(String, PathBuf)> = args
        .iter()
        .enumerate()
        .filter(|(_, a)| *a == "--picture")
        .filter_map(|(i, _)| args.get(i + 1))
        .map(|v| v.split_once('=').map(|(n, p)| (n.to_string(), PathBuf::from(p))).with_context(|| format!("--picture {v}: <name>=<capture>")))
        .collect::<anyhow::Result<_>>()?;
    if pictures.is_empty() {
        bail!("--world-bench: at least one --picture <name>=<capture>");
    }
    let quality = match option("--quality") {
        Some("light") => Quality::Performance,
        Some("sharp") => Quality::High,
        _ => Quality::Balanced,
    };
    let seconds: f64 = option("--seconds").map(str::parse).transpose()?.unwrap_or(6.0);
    let runs: usize = option("--runs").map(str::parse).transpose()?.unwrap_or(1).max(1);
    let modes = list("--modes", &MODES);
    let paths = list("--paths", &PATHS);
    let left = if option("--tangents") == Some("quest") { QUEST_LEFT } else { shots::LEFT_TANGENTS };
    let tangents = [left, [-left[1], -left[0], left[2], left[3]]];
    let priority = option("--gpu-priority");
    if let Some(p) = priority {
        set_gpu_priority(p)?;
    }
    let backend = if args.iter().any(|a| a == "--vulkan-low") {
        Backend::VulkanLow
    } else if args.iter().any(|a| a == "--vulkan") {
        Backend::Vulkan
    } else {
        Backend::Native
    };
    let shots_dir = option("--shots").map(PathBuf::from);
    if let Some(d) = &shots_dir {
        std::fs::create_dir_all(d)?;
    }
    let (adapter, device, queue, low) = open(backend)?;
    let info = adapter.get_info();
    eprintln!("on {} ({:?}{})", info.name, info.backend, if low { ", low priority queue" } else { "" });
    let mut renderer = FaceRenderer::new(device.clone(), queue.clone());
    let timed = renderer.time_batches();
    // Batch 1229, stereo + cull: ORBITERS_NO_CULL=1 measures without box culling.
    renderer.set_culling(std::env::var_os("ORBITERS_NO_CULL").is_none());
    if !timed {
        bail!("{} has no GPU timestamps: nothing to measure per pass", info.name);
    }
    let copies_timed = device.features().contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);
    let mut scenes = Vec::new();
    for (name, file) in &pictures {
        let full = Arc::new(load(file)?);
        eprintln!("{name}: {} splats", full.gaussians.len());
        let started = std::time::Instant::now();
        let (_, cells) = orbiters_reconstruct::cull::build(&full.gaussians);
        let cull_build_ms = started.elapsed().as_secs_f64() * 1e3;
        eprintln!("{name}: cells built in {cull_build_ms:.1} ms, {} cells, {} splats always drawn", cells.len(), cells.always);
        if std::env::var_os("ORBITERS_CULL_DIAG").is_some() {
            // Batch 1229 probe: splats too faint to draw from any view (sigmoid · the 3D filter's ratio below 1/255).
            let g = &full.gaussians;
            let sig = |x: f32| 1.0 / (1.0 + (-x).exp());
            let faint = (0..g.len()).filter(|&i| sig(g.opacity_logits[i]) < 1.0 / 255.0).count();
            let faint3 = (0..g.len())
                .filter(|&i| {
                    let f = g.filter(i);
                    let c3: f32 = g.log_scales[i].iter().map(|l| { let s = l.exp(); s / (s * s + f).sqrt() }).product();
                    sig(g.opacity_logits[i]) * c3 < 1.0 / 255.0
                })
                .count();
            eprintln!("{name}: {faint} faint by opacity, {faint3} with the 3D filter, of {}", g.len());
        }
        for mode in &modes {
            let capture = if *mode == "small" { Arc::new(full.around_subject()) } else { full.clone() };
            let started = std::time::Instant::now();
            renderer.load(&capture)?;
            renderer.finish()?;
            eprintln!("{name} {mode}: loaded on the GPU in {:.1} ms", started.elapsed().as_secs_f64() * 1e3);
            if *mode == "small" {
                renderer.make_transparent()?;
            }
            for path in &paths {
                for run in 0..runs {
                    // The GPU's cost from the replay (steady clocks); batches a second and wall times from the paced run.
                    let shots = shots_dir.as_ref().filter(|_| run == 0).map(|d| (d.as_path(), format!("{name}-{mode}-{path}")));
                    let replay = scene(&mut renderer, &device, &queue, &capture, mode, path, seconds, quality, tangents, false, shots.as_ref().map(|(d, n)| (*d, n.as_str())))?;
                    let scene = scene(&mut renderer, &device, &queue, &capture, mode, path, seconds, quality, tangents, true, None)?;
                    let vram = process_vram_mb(&adapter);
                    let (drawn, entries, active) = renderer.last_view_counts()?;
                    let (in_cells_shown, _) = renderer.last_view_cells();
                    // What a view's cell test costs the CPU (orbiters_reconstruct::cull::Cells::flags), on the last view's camera.
                    let flags_us = renderer.last_camera.map_or(0.0, |cam| {
                        let widen = orbiters_reconstruct::cull::Widening {
                            var_px: 0.3,
                            clamp: [1.3 * 0.5 * cam.width as f32 / cam.fx, 1.3 * 0.5 * cam.height as f32 / cam.fy],
                            near: 0.05,
                        };
                        let mut out = vec![0u32; orbiters_reconstruct::cull::FLAG_WORDS];
                        let started = std::time::Instant::now();
                        for _ in 0..50 {
                            std::hint::black_box(cells.flags(&cam, &widen, &mut out));
                        }
                        started.elapsed().as_secs_f64() * 1e6 / 50.0
                    });
                    if let (Some(cam), true) = (renderer.last_camera, std::env::var_os("ORBITERS_CULL_DIAG").is_some()) {
                        // Batch 1229 probe: why the last view's splats draw nothing (CPU, approximate footprints).
                        let g = &capture.gaussians;
                        let sig = |x: f32| 1.0 / (1.0 + (-x).exp());
                        let (mut behind, mut faint, mut aside, mut inside) = (0, 0, 0, 0);
                        for i in 0..g.len() {
                            let p = cam.to_camera(g.means[i]);
                            if p[2] < 0.05 {
                                behind += 1;
                                continue;
                            }
                            if sig(g.opacity_logits[i]) < 1.0 / 255.0 {
                                faint += 1;
                                continue;
                            }
                            let ls = g.log_scales[i];
                            let r = 3.33 * ls[0].max(ls[1]).max(ls[2]).exp() / p[2];
                            let (u, v) = (p[0] / p[2], p[1] / p[2]);
                            let (l, rt) = (-(cam.cx + 0.5) / cam.fx, (cam.width as f32 - 0.5 - cam.cx) / cam.fx);
                            let (t, b) = (-(cam.cy + 0.5) / cam.fy, (cam.height as f32 - 0.5 - cam.cy) / cam.fy);
                            if u + r < l || u - r > rt || v + r < t || v - r > b {
                                aside += 1;
                            } else {
                                inside += 1;
                            }
                        }
                        eprintln!("{name} {mode} {path}: last view {}x{} f {:.0}: {behind} behind, {faint} faint, {aside} aside, {inside} inside, {drawn} drawn", cam.width, cam.height, cam.fx);
                    }
                    let (tiles_used, tile_max, tile_p99) = renderer.last_view_tiles()?;
                    eprintln!("{name} {mode} {path} run {run}: replayed {}; paced {}", summary_line(&replay), summary_line(&scene));
                    scenes.push(json!({
                        "picture": name, "splats": full.gaussians.len(), "splats_loaded": capture.gaussians.len(), "mode": mode, "path": path, "run": run,
                        "splats_active_last": active, "splats_in_cells_shown_last_view": in_cells_shown, "cull_build_ms": cull_build_ms, "cull_flags_us": flags_us, "cells_always": cells.always, "splats_drawn_last_view": drawn, "tile_entries_last_view": entries, "vram_mb": vram,
                        "tiles_used_last_view": tiles_used, "tile_list_max_last_view": tile_max, "tile_list_p99_last_view": tile_p99,
                        "scene": scene, "replay": replay,
                    }));
                }
            }
        }
    }
    let report = json!({
        "adapter": info.name, "backend": format!("{:?}", info.backend), "low_priority_queue": low, "gpu_priority": priority,
        "quality": quality.label(), "seconds": seconds, "runs": runs, "tangents": if left == QUEST_LEFT { "quest" } else { "index" },
        "copies_timed": copies_timed, "version": orbiters_core::app_version(),
        "measurement": "GPU timestamps around every pass of the overlay's renderer; wall = the render thread's draw and wait; no SteamVR, no game",
        "scenes": scenes,
    });
    std::fs::write(out.join("bench.json"), serde_json::to_string_pretty(&report)?)?;
    let table = table(&report);
    std::fs::write(out.join("table.md"), &table)?;
    println!("{table}");
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Backend {
    Native,
    Vulkan,
    VulkanLow,
}

/// The overlay's device (`render::device_with`, timed), or the same on Vulkan for the probe.
fn open(backend: Backend) -> anyhow::Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue, bool)> {
    if backend == Backend::Native {
        let (a, d, q) = render::device_with(None, true)?;
        return Ok((a, d, q, false));
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::VULKAN, ..wgpu::InstanceDescriptor::new_without_display_handle() });
    let adapter = orbiters_reconstruct::gpu::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() }))
        .map_err(|e| anyhow::anyhow!("no Vulkan adapter: {e}"))?;
    let desc = wgpu::DeviceDescriptor {
        label: Some("3d-worlds bench"),
        required_features: adapter.features() & (wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS),
        required_limits: adapter.limits(),
        memory_hints: crate::gpu::WINDOW_MEMORY,
        ..Default::default()
    };
    if backend == Backend::VulkanLow {
        // SAFETY: the descriptor asks only for what the adapter has.
        let (d, q) = unsafe { orbiters_reconstruct::gpu::low_priority_device(&adapter, &desc) }?;
        return Ok((adapter, d, q, true));
    }
    let (d, q) = orbiters_reconstruct::gpu::block_on(adapter.request_device(&desc)).map_err(|e| anyhow::anyhow!("Vulkan device: {e}"))?;
    Ok((adapter, d, q, false))
}

/// This process's GPU scheduling class (`D3DKMTSetProcessSchedulingPriorityClass`, gdi32): every device of it, the overlay's D3D11 hand-over
/// and the window included.
#[cfg(windows)]
fn set_gpu_priority(word: &str) -> anyhow::Result<()> {
    use windows::core::s;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let class = match word {
        "idle" => 0,
        "below" => 1,
        "normal" => 2,
        "above" => 3,
        _ => bail!("--gpu-priority idle|below|normal|above"),
    };
    // SAFETY: gdi32's export of this name has this signature (d3dkmthk.h): a process handle and the class, an NTSTATUS back.
    unsafe {
        let gdi = LoadLibraryA(s!("gdi32.dll"))?;
        let f = GetProcAddress(gdi, s!("D3DKMTSetProcessSchedulingPriorityClass")).context("gdi32 has no D3DKMTSetProcessSchedulingPriorityClass")?;
        let set: unsafe extern "system" fn(windows::Win32::Foundation::HANDLE, i32) -> i32 = std::mem::transmute(f);
        let status = set(GetCurrentProcess(), class);
        if status != 0 {
            bail!("D3DKMTSetProcessSchedulingPriorityClass({word}): NTSTATUS {status:#x}");
        }
    }
    eprintln!("GPU scheduling class {word}");
    Ok(())
}

#[cfg(not(windows))]
fn set_gpu_priority(_: &str) -> anyhow::Result<()> {
    bail!("--gpu-priority: Windows only")
}

/// A session folder (its reconstruction, as the overlay reads a local picture), a PC tree or a `.splat`.
fn load(file: &Path) -> anyhow::Result<Capture> {
    if file.is_dir() {
        return catalog::read_local(file, &Default::default());
    }
    shots::load(file, None, None)
}

/// This process's graphics memory on the adapter (DXGI's local segment), MB.
fn process_vram_mb(adapter: &wgpu::Adapter) -> Option<u64> {
    #[cfg(windows)]
    {
        // SAFETY: a read-only query of the adapter's DXGI object.
        unsafe {
            adapter.as_hal::<wgpu::hal::api::Dx12>().and_then(|a| {
                let mut info = windows::Win32::Graphics::Dxgi::DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                a.as_raw().QueryVideoMemoryInfo(0, windows::Win32::Graphics::Dxgi::DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info).ok().map(|()| info.CurrentUsage >> 20)
            })
        }
    }
    #[cfg(not(windows))]
    {
        let _ = adapter;
        None
    }
}

/// A camera at `eye` looking at `at`, up kept up.
fn looking(eye: V3, at: V3) -> Matrix34 {
    let back = stereo::sub(eye, at);
    let back = stereo::scale(back, 1.0 / stereo::length(back).max(1e-6));
    let right = stereo::cross([0.0, 1.0, 0.0], back);
    let right = stereo::scale(right, 1.0 / stereo::length(right).max(1e-6));
    let up = stereo::cross(back, right);
    Matrix34 { m: [[right[0], up[0], back[0], eye[0]], [right[1], up[1], back[1], eye[1]], [right[2], up[2], back[2], eye[2]]] }
}

/// The head at `t` seconds on `path`, around `focus` (what it looks at: the small picture's middle, or a point ahead in the room).
fn head_at(path: &str, t: f32, focus: V3) -> Matrix34 {
    let start = stereo::position(&START);
    let tau = std::f32::consts::TAU;
    match path {
        "orbit" => {
            // A slow sway round where the person stands, looking at the focus: a 20 cm circle at about 9 cm/s.
            let a = 0.45 * t;
            let eye = [start[0] + 0.2 * a.sin(), start[1], start[2] + 0.2 * (1.0 - a.cos())];
            looking(eye, focus)
        }
        "turn" => shots::turn(&START, (tau * t / 1.2).sin() * 70f32.to_radians(), 0.0),
        "walk" => {
            let mut head = START;
            // ±1 m ahead and back at 1 m/s (a triangle wave of period 4 s).
            let phase = (t / 4.0).fract();
            let z = if phase < 0.5 { -4.0 * phase } else { -4.0 * (1.0 - phase) } + 1.0;
            head.m[2][3] = z - 1.0;
            head
        }
        _ => START,
    }
}

/// One batch drawn: what it was, its wall time, its passes.
struct Drawn {
    kind: Kind,
    wall_ms: f64,
    times: PassTimes,
    wide_pixels: u64,
    resampled_texels: u64,
    copied_bytes: u64,
    redraw: bool,
}

/// One scene: `seconds` of `path`, batches admitted as the overlay admits them.
#[allow(clippy::too_many_arguments)]
fn scene(
    renderer: &mut FaceRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    capture: &Arc<Capture>,
    mode: &str,
    path: &str,
    seconds: f64,
    quality: Quality,
    tangents: [[f32; 4]; 2],
    paced: bool,
    shots: Option<(&Path, &str)>,
) -> anyhow::Result<Value> {
    let small = (mode == "small").then(|| Small::new(&capture.view, &START, capture.small_reach()));
    let placement = match &small {
        Some(s) => s.placement(capture.view.eye()),
        None => Placement::at(&capture.view, &START),
    };
    let clip = small.as_ref().map(|s| (stereo::Cut::of(s, &capture.view), capture.clone()));
    let count = match (&small, &clip) {
        (Some(s), Some((cut, _))) if !cut.reaches_the_far_end() => capture.gaussians.len().min(capture.within(s.reach() + s.moved_by())),
        _ => capture.gaussians.len(),
    };
    // What the head looks at: the small picture's middle, else 1.5 m ahead.
    let focus = match &small {
        Some(s) => s.anchor,
        None => stereo::add(stereo::position(&START), [0.0, 0.0, -1.5]),
    };
    let pixels = quality.pixels();
    let width = pixels + 2 * MARGIN;
    // The wide views' pixels per unit of tangent (batch 1229 probe: ORBITERS_WIDE_PER_TAN=<px> measures a batch's cost against its resolution).
    let per_tan = std::env::var("ORBITERS_WIDE_PER_TAN").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(quality.wide_per_tan());
    let targets: Vec<wgpu::Texture> = (0..12).map(|_| render::face_texture(device, width)).collect();
    let target_refs: Vec<&wgpu::Texture> = targets.iter().collect();
    let cube_around = |eyes: [V3; 2]| Cube { center: stereo::scale(stereo::add(eyes[0], eyes[1]), 0.5), half: HALF_M, pixels, margin: MARGIN };
    let views0 = shots::eye_views(&head_at(path, 0.0, focus));
    let eyes0 = [stereo::position(&views0[0]), stereo::position(&views0[1])];
    let mut cube = cube_around(eyes0);
    let mut slot = [0usize; 6];
    let mut id = 0u64;
    // The first cube, drawn whole and not counted (as the overlay's picture appears), then a warm-up batch.
    let draw = |renderer: &mut FaceRenderer, job: &Job| -> anyhow::Result<Drawn> {
        let (redraw, wall_ms) = render::timed(|| view::draw(renderer, job, &target_refs));
        let redraw = redraw?;
        let times = renderer.take_times().unwrap_or_default();
        let w = job.cube.width() as u64;
        let (wide_pixels, resampled) = match &job.work {
            Work::Wide { cameras, faces } => (
                cameras.iter().map(|c| c.width as u64 * c.height as u64).sum(),
                faces.iter().map(|&(f, _)| (0..2).filter(|&e| job.cube.face_in(f, &cameras[e])).count() as u64).sum::<u64>() * w * w,
            ),
            Work::Faces(faces) => (faces.len() as u64 * 2 * w * w, 0),
            Work::Switch { cameras, faces } => (
                cameras.iter().map(|c| c.width as u64 * c.height as u64).sum::<u64>() + faces.len() as u64 * (w.div_ceil(2) * w.div_ceil(2)),
                faces.iter().map(|&(f, _)| 2 + (0..2).filter(|&e| job.cube.face_in(f, &cameras[e])).count() as u64).sum::<u64>() * w * w,
            ),
        };
        Ok(Drawn { kind: job.work.kind(), wall_ms, times, wide_pixels, resampled_texels: resampled, copied_bytes: job.work.faces().len() as u64 * 2 * w * w * 4, redraw })
    };
    let job_of = |id: u64, cube: Cube, eyes: [V3; 2], work: Work| Job { id, cube, cube_index: 0, placement, eyes, work, count, clip: clip.clone(), opening: None, wait: 0 };
    draw(renderer, &job_of(id, cube, eyes0, Work::Faces((0..6).map(|f| (f, 0)).collect())))?;
    id += 1;
    let wide_job = |id: u64, cube: &Cube, views: &[Matrix34; 2], eyes: [V3; 2], slot: &mut [usize; 6]| -> Option<Job> {
        let cameras = PlayCamera::wide_pair(views, tangents, WIDE_MARGIN, per_tan, 3072);
        let faces: Vec<(usize, usize)> = (0..6).filter(|&f| cameras.iter().any(|c| cube.face_in(f, c))).map(|f| (f, 1 - slot[f])).collect();
        if faces.is_empty() {
            return None;
        }
        for &(f, s) in &faces {
            slot[f] = s;
        }
        Some(job_of(id, *cube, eyes, Work::Wide { cameras, faces }))
    };
    if let Some(job) = wide_job(id, &cube, &views0, eyes0, &mut slot) {
        draw(renderer, &job)?;
        id += 1;
    }
    let mut pacer = Pacer::default();
    let mut drawn: Vec<Drawn> = Vec::new();
    let mut last: Option<([V3; 2], V3)> = None;
    let mut prev: Option<(f32, [V3; 2], V3)> = None;
    let (mut was_still, mut settling) = (true, false);
    let forced = path == "still";
    let mut last_forced: Option<Instant> = None;
    let start = Instant::now();
    let mut step = 0u32;
    let mut shot = 0u32;
    loop {
        // Replayed: the path's poses 30 times a simulated second, each due batch drawn at once after the last, so the GPU never idles
        // (its clocks stay as a busy game keeps them). Paced: in real time, as the overlay admits them.
        let t = if paced { start.elapsed().as_secs_f32() } else { step as f32 / REPLAY_HZ };
        if t as f64 >= seconds {
            break;
        }
        step += 1;
        if paced {
            let now = Instant::now();
            pacer.configure(now, quality.rate());
            if let Some(wait) = pacer.wake_after(now) {
                std::thread::sleep(wait);
            }
        }
        let t = if paced { start.elapsed().as_secs_f32() } else { t };
        let head = head_at(path, t, focus);
        let views = shots::eye_views(&head);
        let eyes = [stereo::position(&views[0]), stereo::position(&views[1])];
        let looking_at = stereo::scale(stereo::axis(&head, 2), -1.0);
        // Motion as SteamVR's velocities would say it, from the path itself.
        let (speed, angular) = match prev {
            Some((t0, e0, l0)) if t > t0 => {
                let dt = t - t0;
                let mid = |e: [V3; 2]| stereo::scale(stereo::add(e[0], e[1]), 0.5);
                (stereo::length(stereo::sub(mid(eyes), mid(e0))) / dt, stereo::dot(l0, looking_at).clamp(-1.0, 1.0).acos() / dt)
            }
            _ => (0.0, 0.0),
        };
        prev = Some((t, eyes, looking_at));
        let moving = speed > 0.02 || angular > 10f32.to_radians();
        let quiet = speed < 0.001 && angular < 0.5f32.to_radians();
        settling |= !was_still && quiet;
        was_still = quiet;
        let job = if eyes.iter().any(|e| !cube.holds(*e, REACH_M)) {
            // A new cube around the head (the overlay's cube switch, view::Work::Switch; ORBITERS_WHOLE_SWITCH=1: its twelve faces drawn whole, as
            // before batch 1229's stereo + cull).
            cube = cube_around(eyes);
            last = Some((eyes, looking_at));
            let faces = (0..6).map(|f| (f, 1 - slot[f])).collect::<Vec<_>>();
            for &(f, s) in &faces {
                slot[f] = s;
            }
            let work = if std::env::var_os("ORBITERS_WHOLE_SWITCH").is_some() {
                Work::Faces(faces)
            } else {
                Work::Switch { cameras: PlayCamera::wide_pair(&views, tangents, WIDE_MARGIN, per_tan, 3072), faces }
            };
            Some(job_of(id, cube, eyes, work))
        } else {
            let due = if forced {
                !paced || last_forced.is_none_or(|at| at.elapsed().as_secs_f32() >= 1.0 / quality.rate())
            } else {
                last.is_none_or(|(from, look)| {
                    (0..2).any(|e| pacing::translation_due(stereo::length(stereo::sub(eyes[e], from[e])), moving, quiet, settling))
                        || stereo::dot(look, looking_at).clamp(-1.0, 1.0).acos() > view::TURNED
                })
            };
            if due {
                settling = false;
                last = Some((eyes, looking_at));
                last_forced = Some(Instant::now());
                wide_job(id, &cube, &views, eyes, &mut slot)
            } else {
                None
            }
        };
        let Some(job) = job else {
            if paced {
                std::thread::sleep(Duration::from_millis(2));
            }
            continue;
        };
        id += 1;
        let asked = Instant::now();
        pacer.admitted(asked, job.id);
        let d = draw(renderer, &job)?;
        pacer.completed(job.id, d.kind, asked.elapsed());
        if let Some((dir, prefix)) = shots.filter(|_| d.kind == Kind::Wide && (forced || t >= 0.5) && shot < if forced { 1 } else { 5 }) {
            for eye in 0..2 {
                if let Some(texture) = renderer.wide_picture(eye) {
                    let pixels = render::read_texture(device, queue, texture)?;
                    shots::write_png(&dir.join(format!("{prefix}-{shot}-{}.png", ["left", "right"][eye])), texture.width(), texture.height(), &pixels)?;
                }
            }
            shot += 1;
        }
        drawn.push(d);
    }
    let elapsed = if paced { start.elapsed().as_secs_f64() } else { seconds };
    Ok(summarize(&drawn, elapsed, forced))
}

fn percentile(values: &mut [f64], q: f64) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    Some(round3(values[((values.len() - 1) as f64 * q).round() as usize]))
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn stats(mut values: Vec<f64>) -> Value {
    json!({ "p50": percentile(&mut values, 0.5), "p95": percentile(&mut values, 0.95), "n": values.len() })
}

fn summarize(drawn: &[Drawn], elapsed: f64, forced: bool) -> Value {
    let kinds = [(Kind::Wide, "wide"), (Kind::Cube, "cube"), (Kind::Face, "face")];
    let mut by_kind = serde_json::Map::new();
    for (kind, word) in kinds {
        let these: Vec<&Drawn> = drawn.iter().filter(|d| d.kind == kind).collect();
        if these.is_empty() {
            continue;
        }
        let mut passes = serde_json::Map::new();
        for name in PASSES {
            let ms: Vec<f64> = these.iter().map(|d| d.times.passes.iter().filter(|p| p.0 == name).map(|p| p.1).sum()).collect();
            if ms.iter().any(|v| *v > 0.0) {
                passes.insert(name.into(), stats(ms));
            }
        }
        by_kind.insert(
            word.into(),
            json!({
                "batches": these.len(),
                "gpu_busy_ms": stats(these.iter().map(|d| d.times.busy_ms).collect()),
                "gpu_span_ms": stats(these.iter().map(|d| d.times.span_ms).collect()),
                "wall_ms": stats(these.iter().map(|d| d.wall_ms).collect()),
                "passes": passes,
                "dispatches": stats(these.iter().map(|d| d.times.dispatches as f64).collect()),
                "submits": stats(these.iter().map(|d| d.times.submits as f64).collect()),
                "wide_pixels": these[0].wide_pixels, "resampled_texels": stats(these.iter().map(|d| d.resampled_texels as f64).collect()),
                "copied_mb": stats(these.iter().map(|d| d.copied_bytes as f64 / 1e6).collect()),
                "redraws": these.iter().filter(|d| d.redraw).count(),
            }),
        );
    }
    let gpu_total: f64 = drawn.iter().map(|d| d.times.busy_ms).sum();
    json!({
        "seconds": round2(elapsed),
        "forced_batches_while_still": forced,
        "batches": drawn.len(),
        "batches_per_second": round2(drawn.len() as f64 / elapsed),
        "gpu_share": round3(gpu_total / 1000.0 / elapsed),
        "kinds": by_kind,
    })
}

fn summary_line(scene: &Value) -> String {
    let w = &scene["kinds"]["wide"];
    format!(
        "{} batches ({}/s), wide GPU p50 {} ms p95 {} ms, wall p50 {} ms, cubes {}",
        scene["batches"], scene["batches_per_second"], w["gpu_busy_ms"]["p50"], w["gpu_busy_ms"]["p95"], w["wall_ms"]["p50"], scene["kinds"]["cube"]["batches"]
    )
}

fn cell(v: &Value) -> String {
    match v.as_f64() {
        Some(x) if x >= 100.0 => format!("{x:.0}"),
        Some(x) => format!("{x:.2}"),
        None => "–".into(),
    }
}

/// The report as tables: one row a scene (wide batches; cubes apart), then the passes' medians and 95th percentiles, then the runs' spread.
fn table(report: &Value) -> String {
    let mut s = format!(
        "# 3D picture frames in the overlay: {} on {} ({}), quality {}, {} s a scene, tangents {}{}\n\n",
        report["version"].as_str().unwrap_or(""),
        report["adapter"].as_str().unwrap_or(""),
        report["backend"].as_str().unwrap_or(""),
        report["quality"].as_str().unwrap_or(""),
        report["seconds"],
        report["tangents"].as_str().unwrap_or(""),
        if report["copies_timed"].as_bool() == Some(true) { "" } else { " (copies not timed on this device)" },
    );
    s += "Batch = one wide view per eye resampled into the faces it covers and copied to SteamVR's textures. GPU = the sum of a batch's timed passes, from the path REPLAYED back to back (the GPU kept busy, as beside a game: steady clocks); span = first pass start to last pass end. Batches/s, wall (the render thread's draw and wait) and paced GPU come from the same path in real time, admitted as the overlay admits batches. Still: in use nothing is drawn; the bench draws anyway to say what a batch costs.\n\n";
    s += "| picture | splats | mode | path | run | GPU p50 | GPU p95 | span p50 | batches/s | wall p50 | wall p95 | paced GPU p50 | GPU share | cubes | cube GPU p50 | dispatches | submits | drawn (last view) | tile entries | VRAM MB |\n";
    s += "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n";
    let scenes = report["scenes"].as_array().cloned().unwrap_or_default();
    for sc in &scenes {
        let (r, p) = (&sc["replay"]["kinds"], &sc["scene"]["kinds"]);
        s += &format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} / {} | {} | {} |\n",
            sc["picture"].as_str().unwrap_or(""),
            sc["splats_loaded"],
            sc["mode"].as_str().unwrap_or(""),
            sc["path"].as_str().unwrap_or(""),
            sc["run"],
            cell(&r["wide"]["gpu_busy_ms"]["p50"]),
            cell(&r["wide"]["gpu_busy_ms"]["p95"]),
            cell(&r["wide"]["gpu_span_ms"]["p50"]),
            cell(&sc["scene"]["batches_per_second"]),
            cell(&p["wide"]["wall_ms"]["p50"]),
            cell(&p["wide"]["wall_ms"]["p95"]),
            cell(&p["wide"]["gpu_busy_ms"]["p50"]),
            cell(&sc["scene"]["gpu_share"]),
            r["cube"]["batches"].as_u64().unwrap_or(0),
            cell(&r["cube"]["gpu_busy_ms"]["p50"]),
            cell(&r["wide"]["dispatches"]["p50"]),
            cell(&r["wide"]["submits"]["p50"]),
            sc["splats_drawn_last_view"],
            sc["splats_active_last"],
            sc["tile_entries_last_view"],
            sc["vram_mb"],
        );
    }
    s += "\n## Wide batch passes (replayed), GPU ms p50 / p95\n\n| picture | mode | path | run |";
    for p in PASSES {
        s += &format!(" {p} |");
    }
    s += "\n|---|---|---|---|";
    s += &"---|".repeat(PASSES.len());
    s += "\n";
    for sc in &scenes {
        let passes = &sc["replay"]["kinds"]["wide"]["passes"];
        s += &format!("| {} | {} | {} | {} |", sc["picture"].as_str().unwrap_or(""), sc["mode"].as_str().unwrap_or(""), sc["path"].as_str().unwrap_or(""), sc["run"]);
        for p in PASSES {
            s += &format!(" {} / {} |", cell(&passes[p]["p50"]), cell(&passes[p]["p95"]));
        }
        s += "\n";
    }
    // The runs' spread: each scene's replayed wide GPU p50 over its runs.
    let mut groups: Vec<(String, Vec<f64>)> = Vec::new();
    for sc in &scenes {
        let key = format!("{} {} {}", sc["picture"].as_str().unwrap_or(""), sc["mode"].as_str().unwrap_or(""), sc["path"].as_str().unwrap_or(""));
        let v = sc["replay"]["kinds"]["wide"]["gpu_busy_ms"]["p50"].as_f64();
        match (groups.iter_mut().find(|g| g.0 == key), v) {
            (Some(g), Some(v)) => g.1.push(v),
            (None, Some(v)) => groups.push((key, vec![v])),
            _ => {}
        }
    }
    if groups.iter().any(|g| g.1.len() > 1) {
        s += "\n## Spread over runs (replayed wide GPU p50)\n\n| scene | runs | min | median | max | spread |\n|---|---|---|---|---|---|\n";
        for (key, mut v) in groups {
            v.sort_by(f64::total_cmp);
            let med = v[v.len() / 2];
            s += &format!("| {key} | {} | {:.2} | {:.2} | {:.2} | {:.1} % |\n", v.len(), v[0], med, v[v.len() - 1], (v[v.len() - 1] - v[0]) / med.max(1e-9) * 100.0);
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A room of `n` splats from a fixed seed, read as a `.splat` is.
    fn room(n: usize) -> Capture {
        let mut x = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 40) as f32 / (1u64 << 24) as f32
        };
        let mut bytes = Vec::with_capacity(n * 32);
        for _ in 0..n {
            let p = [next() * 6.0 - 3.0, next() * 3.0, next() * 6.0 - 3.0];
            for v in p.iter().chain([0.02 + next() * 0.05; 3].iter()) {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
            bytes.extend_from_slice(&[(next() * 255.0) as u8, (next() * 255.0) as u8, (next() * 255.0) as u8, 160 + (next() * 90.0) as u8]);
            bytes.extend_from_slice(&[200, 128, 128, 128]);
        }
        let g = orbiters_reconstruct::web::read_splat(&bytes).unwrap();
        Capture::new(g, None, stereo::StartView { position: [0.0, 1.6, 0.0], target: [0.0, 1.6, -1.0], floor: None, eye_height: None })
    }

    /// A new cube, then a wide batch from a turned head; each face texture read back, and the wide batch's times.
    fn faces(renderer: &mut FaceRenderer, device: &wgpu::Device, queue: &wgpu::Queue, capture: &Capture) -> (Vec<Vec<u8>>, Option<PassTimes>) {
        renderer.load(capture).unwrap();
        let quality = Quality::Performance;
        let placement = Placement::at(&capture.view, &START);
        let views = shots::eye_views(&START);
        let eyes = [stereo::position(&views[0]), stereo::position(&views[1])];
        let cube = Cube { center: stereo::scale(stereo::add(eyes[0], eyes[1]), 0.5), half: HALF_M, pixels: quality.pixels(), margin: MARGIN };
        let targets: Vec<wgpu::Texture> = (0..12).map(|_| render::face_texture(device, cube.width())).collect();
        let refs: Vec<&wgpu::Texture> = targets.iter().collect();
        let count = capture.gaussians.len();
        let job = |id, eyes, work| Job { id, cube, cube_index: 0, placement, eyes, work, count, clip: None, opening: None, wait: 0 };
        view::draw(renderer, &job(1, eyes, Work::Faces((0..6).map(|f| (f, 0)).collect())), &refs).unwrap();
        let _ = renderer.take_times();
        let turned = [0, 1].map(|e| shots::turn(&views[e], 0.3, -0.1));
        let cameras = PlayCamera::wide_pair(&turned, [shots::LEFT_TANGENTS, shots::right_tangents()], WIDE_MARGIN, quality.wide_per_tan(), 3072);
        let covered: Vec<(usize, usize)> = (0..6).filter(|&f| cameras.iter().any(|c| cube.face_in(f, c))).map(|f| (f, 1)).collect();
        assert!(!covered.is_empty());
        view::draw(renderer, &job(2, [stereo::position(&turned[0]), stereo::position(&turned[1])], Work::Wide { cameras, faces: covered }), &refs).unwrap();
        let times = renderer.take_times();
        (targets.iter().map(|t| render::read_texture(device, queue, t).unwrap()).collect(), times)
    }

    /// Timing off (the default) asks the device for no timestamp feature and makes no profiler: the renderer is the one the overlay always had.
    /// Timing on changes no texel of what SteamVR is handed, and every pass of a wide batch is timed.
    #[test]
    fn timing_off_costs_nothing_and_on_changes_no_texel() {
        let Ok((_, plain_device, plain_queue)) = render::device_with(None, false) else {
            eprintln!("no GPU adapter here: the batch's timing is not checked"); // i18n: not shown (a test's note)
            return;
        };
        assert!(!plain_device.features().intersects(wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS), "off: no timestamp feature");
        let mut plain = FaceRenderer::new(plain_device.clone(), plain_queue.clone());
        assert!(!plain.time_batches(), "off: no profiler can be made");
        let (_, timed_device, timed_queue) = render::device_with(None, true).unwrap();
        let mut timed = FaceRenderer::new(timed_device.clone(), timed_queue.clone());
        if !timed.time_batches() {
            eprintln!("this GPU has no timestamps: the batch's timing is not checked"); // i18n: not shown (a test's note)
            return;
        }
        let capture = room(20_000);
        let (before, none) = faces(&mut plain, &plain_device, &plain_queue, &capture);
        assert!(none.is_none());
        let (after, times) = faces(&mut timed, &timed_device, &timed_queue, &capture);
        assert!(before == after, "timing the passes changes no texel");
        let times = times.expect("timed");
        let has = |name: &str| times.passes.iter().find(|p| p.0 == name).map(|p| p.2).unwrap_or(0);
        for name in ["project", "scan", "duplicate", "sort", "ranges", "forward", "resample"] {
            assert!(has(name) > 0, "{name} is timed: {times:?}");
        }
        // Batch 1229, kernels: a section's dispatches share one compute pass (the projection with its large splats', the sort's eight digit
        // passes of three dispatches each), and the forward pass writes the picture itself: no present pass is left.
        assert_eq!(has("project"), 2, "one projection an eye");
        assert_eq!(has("sort"), 2, "one sort an eye");
        assert_eq!(has("forward"), 2, "one forward an eye");
        assert_eq!(has("present"), 0, "the forward pass presents");
        if timed_device.features().contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS) {
            assert_eq!(has("copy"), 1, "the faces' copies, once a batch");
        }
        assert!(times.busy_ms > 0.0 && times.span_ms >= times.passes.iter().map(|p| p.1 / p.2.max(1) as f64).fold(0.0, f64::max));
        assert_eq!(times.dispatches, times.passes.iter().map(|p| p.2).sum::<u64>());
        // Each eye's view (one more where a view of a size not drawn before waits for its count), then the resample: no present of its own.
        assert!((3..=5).contains(&times.submits), "each eye's view, then the resample: {}", times.submits);
        assert!(timed.take_times().is_some_and(|t| t.passes.is_empty() && t.submits == 0), "a reading empties it");
    }
}
