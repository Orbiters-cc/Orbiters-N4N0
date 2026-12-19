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
use super::stereo::{self, Cube, Placement, PlayCamera, Quad, Small, V3};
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
/// The paths and modes a bench runs, and those it runs only when asked (`hand`, `small-cube`: batch 1229, small-quad).
const PATHS: [&str; 6] = ["still", "orbit", "turn", "walk", "hand", "look"];
const MODES: [&str; 5] = ["small", "around", "small-cube", "small-hole", "small-hole-cube"];
const ASKED_ONLY: [&str; 5] = ["hand", "look", "small-cube", "small-hole", "small-hole-cube"];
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
            None => all.iter().copied().filter(|a| !ASKED_ONLY.contains(a)).collect(),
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
    if !timed {
        bail!("{} has no GPU timestamps: nothing to measure per pass", info.name);
    }
    let copies_timed = device.features().contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);
    let mut scenes = Vec::new();
    for (name, file) in &pictures {
        let full = Arc::new(load(file)?);
        eprintln!("{name}: {} splats", full.gaussians.len());
        for mode in &modes {
            let capture = if mode.starts_with("small") { Arc::new(full.around_subject()) } else { full.clone() };
            renderer.load(&capture)?;
            if mode.starts_with("small") {
                renderer.make_transparent()?;
            }
            for path in &paths {
                if *path == "hand" && !mode.starts_with("small") {
                    continue;
                }
                for run in 0..runs {
                    // The GPU's cost from the replay (steady clocks); batches a second and wall times from the paced run.
                    let shots = shots_dir.as_ref().filter(|_| run == 0).map(|d| (d.as_path(), format!("{name}-{mode}-{path}")));
                    let replay = scene(&mut renderer, &device, &queue, &capture, mode, path, seconds, quality, tangents, false, shots.as_ref().map(|(d, n)| (*d, n.as_str())))?;
                    let scene = scene(&mut renderer, &device, &queue, &capture, mode, path, seconds, quality, tangents, true, None)?;
                    let vram = process_vram_mb(&adapter);
                    let (drawn, entries, active) = renderer.last_view_counts()?;
                    let (tiles_used, tile_max, tile_p99) = renderer.last_view_tiles()?;
                    eprintln!("{name} {mode} {path} run {run}: replayed {}; paced {}", summary_line(&replay), summary_line(&scene));
                    scenes.push(json!({
                        "picture": name, "splats": full.gaussians.len(), "splats_loaded": capture.gaussians.len(), "mode": mode, "path": path, "run": run,
                        "splats_active_last": active, "splats_drawn_last_view": drawn, "tile_entries_last_view": entries, "vram_mb": vram,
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
        "look" => {
            // From the focus up to 60 degrees over it and back, 3 s a sweep, the eyes still (batch 1229, small-quad: what lies over a small view).
            let to = stereo::sub(focus, start);
            let across = to[0].hypot(to[2]).max(1e-3);
            let lift = to[1].atan2(across) + 60f32.to_radians() * (0.5 - 0.5 * (tau * t / 3.0).cos());
            looking(start, stereo::add(start, [to[0] / across * lift.cos(), lift.sin(), to[2] / across * lift.cos()]))
        }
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

/// Where a hand carrying a small view takes it at `t` seconds (path `hand`, batch 1229 small-quad): from where it stood, ±12 cm across at about
/// 0.3 m/s, ±6 cm up and down, ±4 cm nearer and farther, the head still.
fn hand_at(t: f32) -> V3 {
    let tau = std::f32::consts::TAU;
    [0.12 * (tau * t / 2.5).sin(), 0.06 * (tau * t / 1.7).sin(), 0.04 * (tau * t / 3.1).sin()]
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

/// What SteamVR shows of a small view, read back for the displayed pictures (`--shots`, batch 1229 small-quad).
enum Shown {
    /// Its own surface and its side-by-side picture.
    Quad(Quad, Vec<u8>),
    /// The cube and each face's side-by-side picture.
    Cube(Cube, Vec<Vec<u8>>),
}

/// A displayed picture's size, an Index-like eye's ([`shots::LEFT_TANGENTS`]).
const DISPLAY: (u32, u32) = (1440, 1600);
/// What a see-through small view is shown over in the displayed pictures: a flat grey, as a dim room.
const BEHIND: [f32; 3] = [64.0, 64.0, 64.0];

/// Bilinear, premultiplied, from one eye's half of a side-by-side picture `width` per eye and `height` high; nothing past it.
fn sample_half(rgba: &[u8], width: u32, height: u32, eye: usize, u: f32, v: f32) -> [f32; 4] {
    let (w, h) = (width as i32, height as i32);
    let (x0, y0) = (u.floor() as i32, v.floor() as i32);
    let (fx, fy) = (u - x0 as f32, v - y0 as f32);
    let texel = |x: i32, y: i32| -> [f32; 4] {
        let (x, y) = (x.clamp(0, w - 1), y.clamp(0, h - 1));
        let i = ((y * 2 * w + eye as i32 * w + x) * 4) as usize;
        [rgba[i] as f32, rgba[i + 1] as f32, rgba[i + 2] as f32, rgba[i + 3] as f32]
    };
    let (a, b, c, d) = (texel(x0, y0), texel(x0 + 1, y0), texel(x0, y0 + 1), texel(x0 + 1, y0 + 1));
    std::array::from_fn(|k| {
        let top = a[k] + (b[k] - a[k]) * fx;
        let bottom = c[k] + (d[k] - c[k]) * fx;
        top + (bottom - top) * fy
    })
}

/// Over [`BEHIND`], as SteamVR blends a premultiplied picture over the room.
fn over_behind(c: [f32; 4]) -> [u8; 4] {
    let left = 1.0 - c[3] / 255.0;
    let k = |k: usize| (c[k] + left * BEHIND[k]).round().clamp(0.0, 255.0) as u8;
    [k(0), k(1), k(2), 255]
}

/// Eye `eye`'s displayed picture of what `shown` holds, the eye at `view` ([`DISPLAY`], `tangents`): each pixel's ray through the quad or
/// the face it leaves the cube by, sampled bilinearly, over [`BEHIND`]. Also how much of it shows the capture (alpha), per pixel.
fn displayed(shown: &Shown, view: &Matrix34, tangents: [f32; 4], eye: usize) -> (Vec<u8>, Vec<u8>) {
    let (w, h) = DISPLAY;
    let at = stereo::position(view);
    let mut out = vec![0u8; (w * h * 4) as usize];
    let mut alpha = vec![0u8; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let dir = stereo::eye_ray(view, tangents, w, h, x as f32, y as f32);
            let c = match shown {
                Shown::Quad(quad, rgba) => quad.pixel_hit(at, dir).map(|[u, v]| sample_half(rgba, quad.texels, quad.texels, eye, u, v)),
                Shown::Cube(cube, faces) => {
                    let f = cube.face_hit(at, dir);
                    cube.pixel_hit(f, at, dir).map(|[u, v]| sample_half(&faces[f], cube.width(), cube.width(), eye, u, v))
                }
            }
            .unwrap_or([0.0; 4]);
            let i = (y * w + x) as usize;
            out[i * 4..i * 4 + 4].copy_from_slice(&over_behind(c));
            alpha[i] = c[3].round().clamp(0.0, 255.0) as u8;
        }
    }
    (out, alpha)
}

/// PSNR (dB) and largest difference of RGB over the pixels where either picture shows the capture (`alpha` of either over zero).
fn psnr_where(a: &[u8], b: &[u8], alpha_a: &[u8], alpha_b: &[u8]) -> (f64, u8) {
    let (mut sum, mut n, mut most) = (0f64, 0usize, 0u8);
    for i in 0..alpha_a.len() {
        if alpha_a[i] == 0 && alpha_b[i] == 0 {
            continue;
        }
        for k in 0..3 {
            let d = a[i * 4 + k].abs_diff(b[i * 4 + k]);
            most = most.max(d);
            sum += d as f64 * d as f64;
        }
        n += 3;
    }
    let mse = sum / n.max(1) as f64;
    (if mse <= 1e-12 { 99.0 } else { 10.0 * (255.0f64 * 255.0 / mse).log10() }, most)
}

/// The truth a displayed picture is held against: the eye at `view` drawn straight by the renderer at [`DISPLAY`], with the capture
/// where it is now, over [`BEHIND`].
fn truth(renderer: &mut FaceRenderer, view: &Matrix34, tangents: [f32; 4], placement: &Placement, count: usize) -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
    let (w, h) = DISPLAY;
    let pixels = renderer.render_view(&stereo::eye_camera(view, tangents, w, h, placement), count)?;
    // Its passes are no batch's.
    let _ = renderer.take_times();
    let alpha = pixels.chunks_exact(4).map(|p| p[3]).collect();
    let shown = pixels.chunks_exact(4).flat_map(|p| over_behind([p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32])).collect();
    Ok((shown, alpha))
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
    // `small`: a small view on its own surface (batch 1229, small-quad), as the overlay shows it; `small-cube`: the same on the cube's faces, as it
    // was before; `around`: the capture around the person.
    // `small-hole`, `small-hole-cube`: in a panel's hole held 0.45 m ahead and a little low, facing the eyes (the hand path carries the panel).
    let mut on_quad = mode == "small" || mode == "small-hole";
    let in_hole = mode.starts_with("small-hole");
    let frame = capture.hole_frame();
    let hole_half = [0.084, 0.0355];
    let hole_radius = hole_half[0] * super::SMALL_FILLS_HOLE;
    let hole_at = |t: f32| {
        let by = if path == "hand" { hand_at(t) } else { [0.0; 3] };
        Matrix34 { m: [[1.0, 0.0, 0.0, 0.08 + by[0]], [0.0, 1.0, 0.0, 1.32 + by[1]], [0.0, 0.0, 1.0, -0.45 + by[2]]] }
    };
    let opening_at = |t: f32| {
        in_hole.then(|| super::opening::Opening::in_sheet(hole_at(t), hole_half, [-0.32, -0.2, 0.32, 0.2], hole_radius, super::opening::Look::ours([0x00, 0xda, 0x6d], false)))
    };
    let small0 = mode.starts_with("small").then(|| {
        let s = Small::new(&capture.view, &START, capture.small_reach());
        if in_hole { s.at_dock(&stereo::SmallDock::behind(&capture.view, &hole_at(0.0), hole_radius, frame.1)).framed(frame) } else { s }
    });
    let small_at = |t: f32| {
        small0.map(|mut s| {
            if in_hole {
                s = s.at_dock(&stereo::SmallDock::behind(&capture.view, &hole_at(t), hole_radius, frame.1));
            } else if path == "hand" {
                s.anchor = stereo::add(s.anchor, hand_at(t));
            }
            s
        })
    };
    let opening_now = std::cell::Cell::new(opening_at(0.0));
    let placement_at = |t: f32| match small_at(t) {
        Some(s) => s.placement(capture.view.eye()),
        None => Placement::at(&capture.view, &START),
    };
    let clip = small0.as_ref().map(|s| (stereo::Cut::of(s, &capture.view), capture.clone()));
    let count = match (&small0, &clip) {
        (Some(s), Some((cut, _))) if !cut.reaches_the_far_end() => capture.gaussians.len().min(capture.within(s.reach() + s.moved_by())),
        _ => capture.gaussians.len(),
    };
    let trim = std::env::var("ORBITERS_SMALL_TRIM").ok().and_then(|v| v.parse().ok()).unwrap_or(stereo::SMALL_TRIM);
    let (drawn, drawn_ms) = render::timed(|| clip.as_ref().and_then(|(cut, _)| render::drawn_bounds(capture, cut, count, trim)));
    if small0.is_some() && !paced {
        eprintln!("bounds of {count} splats in {drawn_ms:.1} ms, trim {trim}: {} corners", drawn.as_ref().map_or(0, |d| d.len()));
    }
    let bounds_at = |t: f32| -> Option<Vec<V3>> { stereo::small_bounds(&small_at(t)?, &capture.view, drawn.as_deref().unwrap_or(&[]), opening_at(t).as_ref()) };
    // What the head looks at: the small picture's middle, else 1.5 m ahead.
    let focus = match &small0 {
        Some(s) => s.anchor,
        None => stereo::add(stereo::position(&START), [0.0, 0.0, -1.5]),
    };
    let pixels = quality.pixels();
    let per_tan = quality.wide_per_tan();
    let width = pixels + 2 * MARGIN;
    let quad_texels = view::quad_texels_of(width);
    let targets: Vec<wgpu::Texture> = (0..view::QUAD_TEXTURES).map(|_| render::face_texture(device, width)).chain((0..2).map(|_| render::face_texture(device, quad_texels))).collect();
    let target_refs: Vec<&wgpu::Texture> = targets.iter().collect();
    let cube_around = |eyes: [V3; 2]| Cube { center: stereo::scale(stereo::add(eyes[0], eyes[1]), 0.5), half: HALF_M, pixels, margin: MARGIN };
    let views0 = shots::eye_views(&head_at(path, 0.0, focus));
    let eyes0 = [stereo::position(&views0[0]), stereo::position(&views0[1])];
    let mut cube = cube_around(eyes0);
    let mut quad: Option<Quad> = None;
    let mut slot = [0usize; 6];
    let mut id = 0u64;
    let draw = |renderer: &mut FaceRenderer, job: &Job| -> anyhow::Result<Drawn> {
        let (redraw, wall_ms) = render::timed(|| view::draw(renderer, job, &target_refs));
        let redraw = redraw?;
        let times = renderer.take_times().unwrap_or_default();
        let w = job.cube.width() as u64;
        let (wide_pixels, resampled) = match &job.work {
            Work::Quad { quad, .. } => (2 * quad.pixels[0] as u64 * quad.pixels[1] as u64, 0),
            Work::Wide { cameras, faces } => (
                cameras.iter().map(|c| c.width as u64 * c.height as u64).sum(),
                faces.iter().map(|&(f, _)| (0..2).filter(|&e| job.cube.face_in(f, &cameras[e])).count() as u64).sum::<u64>() * w * w,
            ),
            Work::Faces(faces) => (faces.len() as u64 * 2 * w * w, 0),
        };
        let copied = match &job.work {
            Work::Quad { quad, .. } => 2 * quad.pixels[0] as u64 * quad.pixels[1] as u64 * 4,
            work => work.faces().len() as u64 * 2 * w * w * 4,
        };
        Ok(Drawn { kind: job.work.kind(), wall_ms, times, wide_pixels, resampled_texels: resampled, copied_bytes: copied, redraw })
    };
    let job_of = |id: u64, cube: Cube, placement: Placement, eyes: [V3; 2], work: Work| Job { id, cube, cube_index: 0, placement, eyes, work, count, clip: clip.clone(), opening: opening_now.get(), wait: 0 };
    let wide_job = |id: u64, cube: &Cube, placement: Placement, views: &[Matrix34; 2], eyes: [V3; 2], slot: &mut [usize; 6]| -> Option<Job> {
        let cameras = PlayCamera::wide_pair(views, tangents, WIDE_MARGIN, per_tan, 3072);
        let faces: Vec<(usize, usize)> = (0..6).filter(|&f| cameras.iter().any(|c| cube.face_in(f, c))).map(|f| (f, 1 - slot[f])).collect();
        if faces.is_empty() {
            return None;
        }
        for &(f, s) in &faces {
            slot[f] = s;
        }
        Some(job_of(id, *cube, placement, eyes, Work::Wide { cameras, faces }))
    };
    // The first pictures, drawn whole and not counted (as the overlay's picture appears), then a warm-up batch.
    let placement0 = placement_at(0.0);
    if on_quad {
        let points = bounds_at(0.0).context("a small view's bounds")?;
        if !paced {
            let ys: Vec<f32> = points.iter().map(|p| p[1]).collect();
            let near = points.iter().map(|p| stereo::length(stereo::sub(*p, eyes0[0]))).fold(f32::INFINITY, f32::min);
            let up = points.iter().map(|p| { let d = stereo::sub(*p, eyes0[0]); d[1].atan2(d[0].hypot(d[2])).to_degrees() }).fold((f32::INFINITY, f32::NEG_INFINITY), |a, e| (a.0.min(e), a.1.max(e)));
            eprintln!("  seen from {:.0} to {:.0} degrees over the level, {} points", up.0, up.1, points.len());
            eprintln!(
                "small view in the play space: eyes {:?}, anchor {:?}, heights {:.3}..{:.3}, nearest {near:.3} m",
                eyes0[0],
                small_at(0.0).map(|s| s.anchor),
                ys.iter().copied().fold(f32::INFINITY, f32::min),
                ys.iter().copied().fold(f32::NEG_INFINITY, f32::max)
            );
        }
        match Quad::around(&points, eyes0, HALF_M, per_tan, quad_texels) {
            Some(q) => {
                for _ in 0..2 {
                    slot[0] = 1 - slot[0];
                    draw(renderer, &job_of(id, cube, placement0, eyes0, Work::Quad { quad: q, faces: vec![(0, slot[0])] }))?;
                    id += 1;
                }
                quad = Some(q);
            }
            None => {
                // As the overlay does: the cube shows what no surface of its own holds.
                if !paced {
                    eprintln!("  no surface of its own holds it: the cube shows it");
                }
                on_quad = false;
            }
        }
    }
    if !on_quad {
        draw(renderer, &job_of(id, cube, placement0, eyes0, Work::Faces((0..6).map(|f| (f, 0)).collect())))?;
        id += 1;
        if let Some(job) = wide_job(id, &cube, placement0, &views0, eyes0, &mut slot) {
            draw(renderer, &job)?;
            id += 1;
        }
    }
    // What SteamVR shows: read back after each batch, for the displayed pictures of a small view (`--shots`).
    let display = shots.filter(|_| small0.is_some());
    let read_shown = |renderer: &FaceRenderer, quad: &Option<Quad>, cube: &Cube, slot: &[usize; 6]| -> anyhow::Result<Shown> {
        Ok(match quad {
            Some(q) if on_quad => Shown::Quad(*q, render::read_texture(&renderer.device, &renderer.queue, &targets[view::QUAD_TEXTURES + slot[0]])?),
            _ => Shown::Cube(*cube, (0..6).map(|f| render::read_texture(&renderer.device, &renderer.queue, &targets[f * 2 + slot[f]])).collect::<anyhow::Result<_>>()?),
        })
    };
    let mut shown = match display {
        Some(_) => Some(read_shown(renderer, &quad, &cube, &slot)?),
        None => None,
    };
    let mut display_lines: Vec<Value> = Vec::new();
    let mut pacer = Pacer::default();
    let mut drawn: Vec<Drawn> = Vec::new();
    let mut last: Option<([V3; 2], V3, Placement)> = None;
    let mut prev: Option<(f32, [V3; 2], V3)> = None;
    let (mut was_still, mut settling) = (true, false);
    let forced = path == "still";
    let mut last_forced: Option<Instant> = None;
    let start = Instant::now();
    let mut step = 0u32;
    let mut shot = 0u32;
    let mut frame = 0u32;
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
        let placement = placement_at(t);
        opening_now.set(opening_at(t));
        // What the person sees now: the pictures of the batches before this pose (one replayed step, 33 ms, behind), against the truth.
        if let (Some((dir, prefix)), Some(s)) = (display, shown.as_ref()) {
            let wanted = if forced { frame == 0 && t >= 0.5 } else { (0.5..1.5).contains(&t) };
            if wanted {
                let mut pictures = Vec::new();
                for e in 0..2 {
                    let (seen, seen_alpha) = displayed(s, &views[e], tangents[e], e);
                    let (want, want_alpha) = truth(renderer, &views[e], tangents[e], &placement, count)?;
                    let (psnr, most) = psnr_where(&seen, &want, &seen_alpha, &want_alpha);
                    display_lines.push(json!({ "frame": frame, "t": round3(t as f64), "eye": e, "psnr_vs_truth": round2(psnr), "largest_vs_truth": most }));
                    pictures.push((seen, want));
                }
                if frame % 5 == 0 {
                    let (w, h) = DISPLAY;
                    shots::write_png(&dir.join(format!("{prefix}-display-{frame}.png")), 2 * w, h, &shots::side_by_side(&pictures[0].0, &pictures[1].0, w, h))?;
                    shots::write_png(&dir.join(format!("{prefix}-truth-{frame}.png")), 2 * w, h, &shots::side_by_side(&pictures[0].1, &pictures[1].1, w, h))?;
                }
                frame += 1;
            }
        }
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
        let moving = speed > 0.02 || angular > 10f32.to_radians() || path == "hand";
        let quiet = speed < 0.001 && angular < 0.5f32.to_radians() && path != "hand";
        settling |= !was_still && quiet;
        was_still = quiet;
        let due = if forced {
            !paced || last_forced.is_none_or(|at| at.elapsed().as_secs_f32() >= 1.0 / quality.rate())
        } else {
            last.is_none_or(|(from, look, drawn_with)| {
                drawn_with != placement
                    || (0..2).any(|e| pacing::translation_due(stereo::length(stereo::sub(eyes[e], from[e])), moving, quiet, settling))
                    // A head turn needs no new picture of a small view's own surface: it is world-locked, right from any direction.
                    || (!on_quad && stereo::dot(look, looking_at).clamp(-1.0, 1.0).acos() > view::TURNED)
            })
        };
        enum Batch {
            Job(Job),
            Quad(Quad),
        }
        let batch = if on_quad {
            let points = bounds_at(t).context("a small view's bounds")?;
            let held = quad.and_then(|q| q.holding(&points, eyes, per_tan));
            if held.is_none() || due {
                if held.is_none() && !paced && quad.is_some() {
                    eprintln!("  a new surface at {t:.2} s");
                }
                quad = match held {
                    Some(q) => Some(q),
                    None => Some(Quad::around(&points, eyes, HALF_M, per_tan, quad_texels).context("a small view's own surface (the bench does not move to the cube midway)")?),
                };
                slot[0] = 1 - slot[0];
                settling = false;
                last = Some((eyes, looking_at, placement));
                last_forced = Some(Instant::now());
                quad.map(Batch::Quad)
            } else {
                None
            }
        } else if eyes.iter().any(|e| !cube.holds(*e, REACH_M)) {
            // A new cube around the head, its six faces at once (the overlay's cube switch).
            cube = cube_around(eyes);
            last = Some((eyes, looking_at, placement));
            let faces = (0..6).map(|f| (f, 1 - slot[f])).collect::<Vec<_>>();
            for &(f, s) in &faces {
                slot[f] = s;
            }
            Some(Batch::Job(job_of(id, cube, placement, eyes, Work::Faces(faces))))
        } else if due {
            settling = false;
            last = Some((eyes, looking_at, placement));
            last_forced = Some(Instant::now());
            wide_job(id, &cube, placement, &views, eyes, &mut slot).map(Batch::Job)
        } else {
            None
        };
        let Some(batch) = batch else {
            if paced {
                std::thread::sleep(Duration::from_millis(2));
            }
            continue;
        };
        id += 1;
        let asked = Instant::now();
        pacer.admitted(asked, id);
        let d = match &batch {
            Batch::Job(job) => draw(renderer, job)?,
            Batch::Quad(q) => draw(renderer, &job_of(id, cube, placement, eyes, Work::Quad { quad: *q, faces: vec![(0, slot[0])] }))?,
        };
        pacer.completed(id, d.kind, asked.elapsed());
        if display.is_some() {
            shown = Some(read_shown(renderer, &quad, &cube, &slot)?);
        }
        if let Some((dir, prefix)) = shots.filter(|_| small0.is_none() && d.kind == Kind::Wide && (forced || t >= 0.5) && shot < if forced { 1 } else { 5 }) {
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
    if let Some((dir, prefix)) = display {
        let lines: Vec<String> = display_lines.iter().map(|l| l.to_string()).collect();
        std::fs::write(dir.join(format!("{prefix}-display.jsonl")), lines.join("\n") + "\n")?;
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
