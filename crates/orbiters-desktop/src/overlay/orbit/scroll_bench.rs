//! `orbiters-desktop --orbit-scroll-bench [--out <folder>] [--only desktop|vr] [--sheets worlds,social,history,pictures]
//! [--size <w>x<h>] [--seconds <s>] [--origin <x>,<y>] [--gpu-load]`
//!
//! Repeatable scroll-FPS measurement harness for the overlay sheets on both the real desktop-overlay path
//! (real Win32 `PanelWindow` / `UpdateLayeredWindow` or active desktop presenter, real wall-clock loop) and
//! the VR path up to D3D11 texture upload (`OverlayTextures::write_part` on the default GPU, with D3D11
//! GPU timestamp queries — no SteamVR or VRChat started).
//!
//! Measures, per sheet (Worlds, Social friends list, Video history, Pictures gallery):
//! - Scripted scroll (wheel steps at 120 Hz for 5 s on desktop; continuous thumbstick scroll for 5 s in VR)
//! - Inertial fling (drag + throw on VR; fling throw on desktop)
//! - At rest (2 s with no input: verifies zero paints, zero uploads, minimal CPU/GPU cost)
//!
//! Records per presented frame: input-to-present latency, presented frame interval (mean, p50, p95, p99, worst),
//! effective presented FPS, time in facts/layout/tessellation/raster/finish/copy/present/worker, process CPU ms/s
//! (`GetProcessTimes`), D3D11 GPU ms/s, megapixels/s, and optional concurrent GPU-load FPS impact (`--gpu-load`).
//!
//! All content is synthetic and isolated to private scratch folders via `harness::PRIVATE`: never touches
//! real user folders, settings, or the network.

use super::desk_shared::Hints;
use super::desktop::{self, DesktopGpuSheet, PanelWindow};
use super::gpu_sheet::GpuSheetRenderer;
use super::pacing::{monitor_refresh_hz, HighResTimer, ScrollPacer};
use super::panels::{self, Action, Sheet};
use super::vr;
use super::zones::{self, Around, Placed, Zone};
use super::{LoadedRecent, Panels};
use crate::state::Snapshot;
use anyhow::Context as _;
use egui::{pos2, vec2, Color32, ColorImage, Pos2, Vec2};
use orbiters_core::appearance::AppearanceSettings;
use orbiters_core::launcher::{Friend, FriendGroup, GroupKind, InstanceAccess, Place, Platform, Presence, Rank, Source, Status, Whereabouts};
use orbiters_core::settings::Settings;
use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{FILETIME, POINT};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Query, D3D11_ASYNC_GETDATA_DONOTFLUSH, D3D11_QUERY_DATA_TIMESTAMP_DISJOINT, D3D11_QUERY_DESC,
    D3D11_QUERY_TIMESTAMP, D3D11_QUERY_TIMESTAMP_DISJOINT,
};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

/// How many synthetic pictures/worlds/videos/friends each sheet loads.
const WORLDS_COUNT: usize = 120;
const FRIENDS_COUNT: usize = 200;
const HISTORY_COUNT: usize = 120;
const PICTURES_COUNT: usize = 120;
/// Synthetic picture pool size on disk (hard-linked beyond this, matching `paint_bench`).
const UNIQUE_PICTURES: usize = 60;
/// Wheel step injection rate on desktop (120 Hz).
const WHEEL_HZ: f64 = 120.0;
/// Duration of the at-rest verification phase.
const REST_SECS: f64 = 2.0;

static BENCH_PICTURES: OnceLock<Vec<(PathBuf, u64)>> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BenchMode {
    Desktop,
    Vr,
}

impl BenchMode {
    fn name(self) -> &'static str {
        match self {
            BenchMode::Desktop => "desktop",
            BenchMode::Vr => "vr",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BenchSheet {
    Worlds,
    Social,
    History,
    Pictures,
}

impl BenchSheet {
    fn all() -> &'static [BenchSheet] {
        &[BenchSheet::Worlds, BenchSheet::Social, BenchSheet::History, BenchSheet::Pictures]
    }

    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "worlds" => Some(Self::Worlds),
            "social" | "friends" => Some(Self::Social),
            "history" | "video" | "videos" => Some(Self::History),
            "pictures" | "gallery" => Some(Self::Pictures),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Worlds => "worlds",
            Self::Social => "social",
            Self::History => "history",
            Self::Pictures => "pictures",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct FrameRecord {
    at_ms: f64,
    interval_ms: f64,
    input_to_present_ms: f64,
    scroll: f32,
    facts_ms: f64,
    layout_ms: f64,
    tess_ms: f64,
    raster_ms: f64,
    finish_ms: f64,
    copy_ms: f64,
    present_ms: f64,
    turn_ms: f64,
    worker_ms: f64,
    pixels: u64,
}

#[derive(Clone, Debug, Default)]
struct PhaseSummary {
    mode: &'static str,
    sheet: &'static str,
    phase: &'static str,
    wall_s: f64,
    turns: u64,
    paints: u64,
    presents: u64,
    pixels_total: u64,
    cpu_ms_per_s: f64,
    gpu_ms_per_s: Option<f64>,
    gpu_frame_p50_ms: Option<f64>,
    gpu_load_fps: Option<f64>,
    frames: Vec<FrameRecord>,
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn filetime_to_100ns(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

/// Process-wide CPU time (kernel + user across all threads) in seconds.
fn process_cpu_secs() -> f64 {
    let (mut creation, mut exit, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: plain query on the current process pseudo-handle.
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut creation, &mut exit, &mut kernel, &mut user) }.is_ok();
    if !ok {
        return 0.0;
    }
    (filetime_to_100ns(kernel) + filetime_to_100ns(user)) as f64 * 1e-7
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() as f64 * p).ceil() as usize).saturating_sub(1).min(sorted.len() - 1);
    sorted[idx]
}

fn stats(mut vals: Vec<f64>) -> (f64, f64, f64, f64, f64) {
    if vals.is_empty() {
        return (0.0, 0.0, 0.0, 0.0, 0.0);
    }
    let mean = vals.iter().sum::<f64>() / vals.len() as f64;
    vals.sort_by(f64::total_cmp);
    (mean, percentile(&vals, 0.50), percentile(&vals, 0.95), percentile(&vals, 0.99), *vals.last().unwrap_or(&0.0))
}

/// Non-blocking D3D11 GPU timestamp ring (avoids stalling the measured loop while reading GPU time).
struct GpuTimer {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    pending: VecDeque<(ID3D11Query, ID3D11Query, ID3D11Query)>,
    samples_ms: Vec<f64>,
}

impl GpuTimer {
    fn new(device: ID3D11Device, context: ID3D11DeviceContext) -> Self {
        Self { device, context, pending: VecDeque::new(), samples_ms: Vec::new() }
    }

    fn make_query(&self, kind: windows::Win32::Graphics::Direct3D11::D3D11_QUERY) -> Option<ID3D11Query> {
        let desc = D3D11_QUERY_DESC { Query: kind, MiscFlags: 0 };
        let mut q = None;
        // SAFETY: valid D3D11 query descriptor and out pointer.
        unsafe { self.device.CreateQuery(&desc, Some(&mut q)) }.ok()?;
        q
    }

    fn begin(&mut self) -> Option<(ID3D11Query, ID3D11Query, ID3D11Query)> {
        self.harvest(false);
        let queries = (self.make_query(D3D11_QUERY_TIMESTAMP_DISJOINT)?, self.make_query(D3D11_QUERY_TIMESTAMP)?, self.make_query(D3D11_QUERY_TIMESTAMP)?);
        // SAFETY: queries belong to `self.device` / `self.context`.
        unsafe {
            self.context.Begin(&queries.0);
            self.context.End(&queries.1);
        }
        Some(queries)
    }

    fn end(&mut self, queries: Option<(ID3D11Query, ID3D11Query, ID3D11Query)>, keep: bool) {
        if let Some((disjoint, start, end)) = queries {
            // SAFETY: matching End calls on the same context (always close Begin(disjoint)).
            unsafe {
                self.context.End(&end);
                self.context.End(&disjoint);
            }
            if keep {
                self.pending.push_back((disjoint, start, end));
            }
        }
    }

    fn get_data_s_ok<T>(&self, query: &ID3D11Query, out: &mut T, flags: u32) -> bool {
        use windows::core::Interface;
        // SAFETY: `ID3D11Query` inherits from `ID3D11Asynchronous`; `out` matches the exact D3D11 query payload size.
        // Calling the raw vtable method directly distinguishes `S_OK` (data ready) from `S_FALSE` (still in flight),
        // whereas `ID3D11DeviceContext::GetData`'s `Result<()>` maps both `S_OK` and `S_FALSE` to `Ok(())`.
        let hr = unsafe {
            (self.context.vtable().GetData)(
                self.context.as_raw(),
                query.as_raw(),
                std::ptr::from_mut(out).cast(),
                std::mem::size_of::<T>() as u32,
                flags,
            )
        };
        hr == windows::Win32::Foundation::S_OK
    }

    fn harvest(&mut self, wait: bool) {
        if wait && !self.pending.is_empty() {
            // SAFETY: flush queued GPU commands so pending timestamp queries can retire.
            unsafe { self.context.Flush() };
        }
        let deadline = Instant::now() + Duration::from_millis(80);
        while let Some((disjoint, start, end)) = self.pending.front() {
            let mut dj = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
            let flags = if wait { 0 } else { D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32 };
            if !self.get_data_s_ok(disjoint, &mut dj, flags) {
                if wait && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_micros(250));
                    continue;
                }
                if wait {
                    self.pending.clear();
                }
                break;
            }
            let (mut t0, mut t1) = (0u64, 0u64);
            let ok0 = self.get_data_s_ok(start, &mut t0, flags);
            let ok1 = self.get_data_s_ok(end, &mut t1, flags);
            if ok0 && ok1 && !dj.Disjoint.as_bool() && dj.Frequency > 0 && t1 >= t0 {
                self.samples_ms.push((t1 - t0) as f64 * 1000.0 / dj.Frequency as f64);
            }
            self.pending.pop_front();
        }
    }

    fn take_samples(&mut self) -> Vec<f64> {
        self.harvest(true);
        std::mem::take(&mut self.samples_ms)
    }
}

/// Optional concurrent GPU-bound render loop on the primary high-performance GPU (e.g. RTX 4080)
/// to measure how much the overlay perturbs a GPU-bound game's frame rate.
struct GpuLoad {
    stop: Arc<AtomicBool>,
    frames: Arc<AtomicU64>,
    adapter_name: String,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl GpuLoad {
    fn start() -> anyhow::Result<Self> {
        use eframe::wgpu;
        use orbiters_ui::background::{Alone, Backdrop, Scene, Time};
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = orbiters_ui::offscreen::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .context("no high-performance GPU for --gpu-load")?;
        let adapter_name = adapter.get_info().name;
        let (device, queue) = orbiters_ui::offscreen::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits { max_texture_dimension_2d: 8192, ..Default::default() },
            ..Default::default()
        }))?;
        let stop = Arc::new(AtomicBool::new(false));
        let frames = Arc::new(AtomicU64::new(0));
        let (stop_t, frames_t) = (stop.clone(), frames.clone());
        let thread = std::thread::Builder::new().name("scroll-bench-gpu-load".into()).spawn(move || {
            let backdrop = Backdrop::of(Scene::AeroShards2);
            let mut alone = Alone::new(&device);
            let mut n = 0u64;
            while !stop_t.load(Ordering::Relaxed) {
                let mut encoder = device.create_command_encoder(&Default::default());
                let time = Time::moved(1.0 + n as f64 / 120.0);
                // 4 passes at 2560x1440 keeps an RTX 4080 steadily busy (~90-140 fps), like a VRChat scene.
                for _ in 0..4 {
                    let _ = alone.draw(&device, &queue, &mut encoder, &backdrop, time, [2560.0, 1440.0], 1.0);
                }
                queue.submit([encoder.finish()]);
                let _ = device.poll(wgpu::PollType::wait_indefinitely());
                n += 1;
                frames_t.fetch_add(1, Ordering::Relaxed);
            }
        })?;
        // Wait for shader compilation / first 10 frames so warmup doesn't bias baseline.
        let deadline = Instant::now() + Duration::from_secs(10);
        while frames.load(Ordering::Relaxed) < 10 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(Self { stop, frames, adapter_name, thread: Some(thread) })
    }

    fn count(&self) -> u64 {
        self.frames.load(Ordering::Relaxed)
    }
}

impl Drop for GpuLoad {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Generates a rich synthetic 16:9 image (sky gradient, horizon, sun, geometric cards) so thumbnails look realistic
/// and exercise bilinear sampling + varied pixels rather than solid colour fills.
/// The bench's made-up friends, recent pictures and video history (with their thumbnails), for the live test over VRChat ([`super::desktop`]'s
/// `live`): pictures written under `scratch`.
#[cfg(test)]
pub(super) fn live_fixtures(panels: &mut Panels, snap: &mut Snapshot, scratch: &Path) -> anyhow::Result<()> {
    super::ground::make_at_once(true);
    populate_friends(snap);
    let pics = ensure_pictures(&scratch.join("pictures"))?;
    let _ = BENCH_PICTURES.set(pics);
    panels.recents.lister = Some(bench_recents_list);
    panels.history.stand_in(panels::history_sheet::sample(HISTORY_COUNT, 1_800_000_000));
    for i in 0..UNIQUE_PICTURES.min(HISTORY_COUNT) {
        if i % 5 != 4 {
            panels.stage.host.put_picture(&format!("sample{i:05}"), make_synth_image(i, 320, 180));
        }
    }
    Ok(())
}

fn make_synth_image(n: usize, w: usize, h: usize) -> ColorImage {
    let mut pixels = vec![Color32::BLACK; w * h];
    let (sx, sy) = (((n * 97) % w) as f32, ((n * 53) % (h * 4 / 5).max(1)) as f32);
    let base = [(30 + (n * 37) % 150) as f32, (40 + (n * 71) % 120) as f32, (70 + (n * 13) % 160) as f32];
    let radius = (w as f32 * 0.22).max(20.0);
    for y in 0..h {
        let t = y as f32 / h as f32;
        let row = &mut pixels[y * w..(y + 1) * w];
        for (x, px) in row.iter_mut().enumerate() {
            let dx = x as f32 - sx;
            let dy = y as f32 - sy;
            let sun = (1.0 - (dx * dx + dy * dy).sqrt() / radius).clamp(0.0, 1.0);
            let stripe = if ((x / 32 + y / 32 + n) % 5) == 0 { 16.0 } else { 0.0 };
            *px = Color32::from_rgb(
                (base[0] * (1.0 - t * 0.6) + 200.0 * sun + stripe).min(255.0) as u8,
                (base[1] * (1.0 - t * 0.5) + 150.0 * sun + stripe).min(255.0) as u8,
                (base[2] * (1.0 - t * 0.3) + 60.0 * sun + stripe).min(255.0) as u8,
            );
        }
    }
    ColorImage { size: [w, h], source_size: vec2(w as f32, h as f32), pixels }
}

fn ensure_pictures(dir: &Path) -> anyhow::Result<Vec<(PathBuf, u64)>> {
    std::fs::create_dir_all(dir)?;
    let mut out: Vec<(PathBuf, u64)> = Vec::with_capacity(PICTURES_COUNT);
    for n in 0..PICTURES_COUNT {
        if n >= UNIQUE_PICTURES {
            let path = dir.join(format!("scroll-bench-{n:04}.png"));
            if !path.exists() {
                std::fs::hard_link(&out[n % UNIQUE_PICTURES].0, &path)?;
            }
            out.push((path, out[n % UNIQUE_PICTURES].1));
            continue;
        }
        let path = dir.join(format!("scroll-bench-{n:02}.png"));
        if !path.exists() {
            let img = make_synth_image(n, 640, 360);
            let mut rgb = image::RgbImage::new(640, 360);
            for (dst, src) in rgb.pixels_mut().zip(&img.pixels) {
                *dst = image::Rgb([src.r(), src.g(), src.b()]);
            }
            rgb.save(&path).with_context(|| format!("writing {}", path.display()))?;
        }
        let size = std::fs::metadata(&path)?.len();
        out.push((path, size));
    }
    Ok(out)
}

fn bench_recents_list(_sessions: &Path, _folders: &[PathBuf]) -> Vec<LoadedRecent> {
    const WORLDS: [&str; 6] = ["Sky Dream", "Rainy Skyline", "Pacific Dreams (Night)", "After The Rain", "Canine Test Lab", "Starlight Overlook"];
    BENCH_PICTURES
        .get()
        .map(|pictures| {
            pictures
                .iter()
                .enumerate()
                .map(|(n, (path, size))| {
                    let taken = 1_750_000_000 - n as u64 * 86_400;
                    LoadedRecent {
                        key: path.clone(),
                        world_id: String::new(),
                        title: WORLDS[n % WORLDS.len()].to_string(),
                        image: None,
                        asked: false,
                        has_view: false,
                        session: false,
                        picture: false,
                        video: None,
                        taken,
                        modified: taken,
                        source: crate::worlds::Picture::Shot { path: path.clone(), size: *size, width: crate::worlds::THUMB_WIDTH },
                        aspect: 16.0 / 9.0,
                        at: None,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

fn populate_friends(snap: &mut Snapshot) {
    populate_roster(snap, FRIENDS_COUNT);
}

pub(super) fn populate_roster(snap: &mut Snapshot, count: usize) {
    const WORLDS: [&str; 6] = ["Black Cat", "Sunset Bar", "Midnight Rooftop", "Rainy Loft", "Cozy Cabin", "Prism Udon"];
    const STATUS_LINES: [&str; 5] = ["Hanging out with friends", "Exploring new worlds", "Music & chill", "Working on an avatar", ""];
    snap.launcher.source = Source::SignedIn { user_id: "usr_bench_owner".into(), name: "BenchUser".into() };
    snap.launcher.friends.clear();
    snap.launcher.groups.clear();
    let mut fav_ids = Vec::new();
    let mut in_game_ids = Vec::new();
    let mut web_ids = Vec::new();
    let mut offline_ids = Vec::new();
    for i in 0..count {
        let id = format!("usr_bench_{i:04}");
        let (presence, status, whereabouts, platform) = if i < 60 {
            in_game_ids.push(id.clone());
            let place = Place {
                world_id: format!("wrld_bench_{:03}", i % WORLDS.len()),
                world_name: WORLDS[i % WORLDS.len()].into(),
                world_picture: String::new(),
                instance_id: format!("{}~friends(usr_bench_owner)~region(eu)", 10000 + i),
                access: InstanceAccess::FriendsPlus,
                region: "eu".into(),
            };
            let st = match i % 4 {
                0 => Status::JoinMe,
                1 => Status::Active,
                2 => Status::AskMe,
                _ => Status::Busy,
            };
            (Presence::InGame, st, if i % 5 == 0 { Whereabouts::Private } else { Whereabouts::World(place) }, Platform::Pc)
        } else if i < 95 {
            web_ids.push(id.clone());
            (Presence::Website, Status::Active, Whereabouts::Website, Platform::Web)
        } else {
            offline_ids.push(id.clone());
            (Presence::Offline, Status::Offline, Whereabouts::Offline, Platform::Unknown)
        };
        let fav = i < 16;
        if fav {
            fav_ids.push(id.clone());
        }
        snap.launcher.friends.push(Friend {
            id,
            name: format!("Friend {:03} · {}", i + 1, ["Aoi", "Kira", "Milo", "Sora", "Nyx", "Ren", "Lumi", "Taro"][i % 8]),
            status,
            status_text: STATUS_LINES[i % STATUS_LINES.len()].into(),
            presence,
            whereabouts,
            platform,
            last_seen: Some(1_800_000_000 - i as i64 * 1800),
            favourite_groups: if fav { vec!["group_0".into()] } else { Vec::new() },
            look: orbiters_core::launcher::Look { rank: Rank::TrustedUser, ..Default::default() },
            ..Default::default()
        });
    }
    snap.launcher.groups = vec![
        FriendGroup { id: "group_0".into(), name: "Close friends".into(), kind: GroupKind::Favourite, members: fav_ids },
        FriendGroup { id: "in-game".into(), name: String::new(), kind: GroupKind::InGame, members: in_game_ids },
        FriendGroup { id: "website".into(), name: String::new(), kind: GroupKind::Website, members: web_ids },
        FriendGroup { id: "offline".into(), name: String::new(), kind: GroupKind::Offline, members: offline_ids },
    ];
}

fn world_entries_and_images() -> (Vec<crate::overlay::worlds::catalog::Entry>, Vec<ColorImage>) {
    let previews: Vec<_> = (0..WORLDS_COUNT)
        .map(|i| {
            serde_json::json!({
                "slot": i,
                "key": i + 1,
                "id": i + 1,
                "worldId": format!("wrld_00000000-0000-4000-8000-{i:012}"),
                "name": format!("Sample World {i:03} — {}", ["Midnight Rooftop", "Rainy Skyline", "Pacific Dreams", "Floating Conservatory", "Neon Alley"][i % 5]),
                "author": format!("Creator {}", i % 19),
                "uploader": "fixture",
                "view": { "position": [0, 1, 0], "target": [0, 1, 1] }
            })
        })
        .collect();
    let entries = crate::overlay::worlds::catalog::parse(&serde_json::json!({"previews": previews}).to_string()).expect("bench world fixtures");
    let images = (0..entries.len()).map(|i| make_synth_image(i, 640, 360)).collect();
    (entries, images)
}

struct BenchRig {
    mode: BenchMode,
    client: Vec2,
    origin: Pos2,
    panels: Panels,
    snap: Arc<Snapshot>,
    hints: Hints,
    pacer: ScrollPacer,
    timer: HighResTimer,
    // Desktop presentation: real click-through layered windows for small parts + D3D11 DirectComposition for `Zone::Takeover`.
    windows: HashMap<Zone, PanelWindow>,
    desktop_gpu: Option<DesktopGpuSheet>,
    // VR presentation: real D3D11 `OverlayTextures` + direct-D3D11 `GpuSheetRenderer` + GPU timestamp timer.
    gpu: Option<orbiters_openvr::gpu::OverlayTextures>,
    vr_gpu_sheet: Option<GpuSheetRenderer>,
    gpu_timer: Option<GpuTimer>,
    handles: HashMap<Zone, orbiters_openvr::OverlayHandle>,
    current_sheet: Option<BenchSheet>,
    pointer: Option<(usize, Pos2)>,
}

impl BenchRig {
    fn new(mode: BenchMode, client: Vec2, origin: Pos2, scratch: &Path, idle: Idle, backend: crate::backend::Ctl) -> anyhow::Result<Self> {
        let mut settings = Settings { sessions_dir: scratch.join("sessions"), picture_folders: Vec::new(), ..Settings::default() };
        settings.appearance = AppearanceSettings::default();
        let mut snap = idle(&settings, &[]);
        snap.steamvr.running = mode == BenchMode::Vr;
        snap.steamvr.overlay = mode == BenchMode::Vr;
        populate_friends(&mut snap);
        let mut panels = match mode {
            BenchMode::Desktop => desktop::desktop_panels(backend),
            BenchMode::Vr => Panels::new(backend, 2.0, true).with_page_worker(),
        };
        panels.recents.lister = Some(bench_recents_list);
        panels.history.stand_in(panels::history_sheet::sample(HISTORY_COUNT, 1_800_000_000));
        // Seed synthetic YouTube thumbnails into `MenuHost` so VideoHistory rows render real scaled images.
        for i in 0..UNIQUE_PICTURES.min(HISTORY_COUNT) {
            if i % 5 != 4 {
                panels.stage.host.put_picture(&format!("sample{i:05}"), make_synth_image(i, 320, 180));
            }
        }
        let (desktop_gpu, gpu, vr_gpu_sheet, gpu_timer, pacer) = match mode {
            BenchMode::Desktop => {
                let dgpu = DesktopGpuSheet::new().map_err(|e| anyhow::anyhow!("DesktopGpuSheet: {e}"))?;
                let timer = GpuTimer::new(dgpu.device().clone(), dgpu.context().clone());
                let pacer = ScrollPacer::new(monitor_refresh_hz(None));
                (Some(dgpu), None, None, Some(timer), pacer)
            }
            BenchMode::Vr => {
                let gpu = orbiters_openvr::gpu::OverlayTextures::new(None).map_err(|e| anyhow::anyhow!("D3D11 OverlayTextures: {e}"))?;
                let sheet = GpuSheetRenderer::new(gpu.device().clone(), gpu.context().clone()).map_err(|e| anyhow::anyhow!("GpuSheetRenderer: {e}"))?;
                let timer = GpuTimer::new(gpu.device().clone(), gpu.context().clone());
                // Match production VR loop cadence (~90 Hz cap, compatible with 72/90 Hz headsets).
                let pacer = ScrollPacer::new(90.0);
                (None, Some(gpu), Some(sheet), Some(timer), pacer)
            }
        };
        Ok(Self {
            mode,
            client,
            origin,
            panels,
            snap: Arc::new(snap),
            hints: Hints::default(),
            pacer,
            timer: HighResTimer::new(),
            windows: HashMap::new(),
            desktop_gpu,
            gpu,
            vr_gpu_sheet,
            gpu_timer,
            handles: HashMap::new(),
            current_sheet: None,
            pointer: None,
        })
    }

    fn places(&self) -> Vec<Placed> {
        match self.mode {
            BenchMode::Vr => vr::quick_menu_places(0),
            BenchMode::Desktop => zones::layout_as(Around::QuickMenu, self.client, false),
        }
    }

    fn open_sheet(&mut self, sheet: BenchSheet) {
        self.current_sheet = Some(sheet);
        self.pointer = None;
        // Ensure Quick Menu is open and places are set.
        let mut places = self.places();
        match self.mode {
            BenchMode::Vr => {
                self.panels.way_back(Some(Around::QuickMenu), &mut places);
                self.panels.takeover_place = Some(vr::sheet_place(Zone::Takeover));
                self.panels.back_place = Some(vr::sheet_place(Zone::SheetBack));
                self.panels.view_taken = false;
            }
            BenchMode::Desktop => {
                (self.panels.takeover_place, self.panels.back_place) = zones::sheet_places(self.client, self.snap.settings.orbit.page_size(true));
                self.panels.hint_place = zones::place(Zone::SheetHint, self.client);
            }
        }
        self.panels.set_open(Some(Around::QuickMenu), places, &self.snap);
        match sheet {
            BenchSheet::Worlds => {
                self.panels.act(Action::Worlds, &self.snap, &mut super::Pressed::default());
                if let Some(worlds) = self.panels.stage.worlds.as_mut() {
                    let (entries, images) = world_entries_and_images();
                    assert!(worlds.freeze_scroll_fixture(entries, images), "worlds scroll fixture ready");
                }
            }
            BenchSheet::Social => {
                self.panels.open_sheet(Sheet::Social, "Social", &self.snap);
                self.panels.social.scroll_on = panels::SocialList::People;
                self.panels.facts.social.scroll_on = panels::SocialList::People;
                // Point over the left friends list so `social_follow_pointer` keeps `SocialList::People` active.
                let idx = self.panels.list.len();
                self.pointer = Some((idx, pos2(150.0, 300.0)));
            }
            BenchSheet::History => {
                self.panels.open_sheet(Sheet::VideoHistory, "Video history", &self.snap);
            }
            BenchSheet::Pictures => {
                self.panels.open_sheet(Sheet::Pictures, "Media", &self.snap);
            }
        }
        self.reset_scroll();
        self.settle_warmup();
    }

    fn reset_scroll(&mut self) {
        self.panels.throw = 0.0;
        self.panels.wheel_bounce = 0.0;
        self.panels.gallery_to = 0.0;
        self.panels.facts.gallery_scroll = 0.0;
        self.panels.scroller.forget();
        if let Some(worlds) = self.panels.stage.worlds.as_mut() {
            worlds.panel.reset_scroll_for_bench();
        }
        if let Some(p) = self.panels.takeover.as_mut() {
            p.dirty = true;
        }
    }

    fn current_scroll(&self) -> (f32, f32) {
        match self.current_sheet {
            Some(BenchSheet::Worlds) => self
                .panels
                .stage
                .worlds
                .as_ref()
                .map_or((0.0, 0.0), |w| (w.panel.list_scroll(), w.panel.max_scroll())),
            Some(_) => {
                let max = self.panels.facts.sheet.map_or(0.0, |s| panels::max_scroll(s, &self.panels.facts));
                (self.panels.facts.gallery_scroll, max)
            }
            None => (0.0, 0.0),
        }
    }

    fn target_scroll(&self) -> f32 {
        match self.current_sheet {
            Some(BenchSheet::Worlds) => self.panels.stage.worlds.as_ref().map_or(0.0, |w| w.panel.list_scroll()),
            _ => self.panels.gallery_to,
        }
    }

    fn inject_fling(&mut self, speed: f32) {
        match self.current_sheet {
            Some(BenchSheet::Worlds) => {
                if let Some(worlds) = self.panels.stage.worlds.as_mut() {
                    worlds.panel.fling_for_bench(speed);
                }
            }
            _ => {
                self.panels.throw = speed;
                if let Some(p) = self.panels.takeover.as_mut() {
                    p.dirty = true;
                }
            }
        }
    }

    /// Runs turns until initial paints, opening springs, and async thumbnail loads settle.
    fn settle_warmup(&mut self) {
        let mut quiet = 0u32;
        let deadline = Instant::now() + Duration::from_secs(6);
        let mut last = Instant::now();
        while Instant::now() < deadline {
            let now = Instant::now();
            let dt = now.duration_since(last).as_secs_f32().clamp(0.001, 0.05);
            last = now;
            let step = self.one_turn(dt, None, None);
            let loading = self.panels.recents.rx.is_some()
                || (self.current_sheet == Some(BenchSheet::Pictures) && self.panels.recents.loaded.iter().take(12).any(|r| r.image.is_none()));
            let busy = self.panels.busy() || step.presented || loading;
            quiet = if busy { 0 } else { quiet + 1 };
            if quiet >= 8 {
                break;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        // Drain any GPU queries from warmup.
        if let Some(timer) = self.gpu_timer.as_mut() {
            let _ = timer.take_samples();
        }
    }

    /// Executes one real loop turn of `desktop.rs` or `vr.rs`, returning detailed per-stage timing.
    fn one_turn(&mut self, dt: f32, wheel_notches: Option<f32>, stick_up: Option<f32>) -> TurnOutcome {
        let turn_start = Instant::now();
        if self.mode == BenchMode::Desktop {
            desktop::pump();
        }
        crate::overlay::paint_phases(true);
        let mut places = self.places();
        match self.mode {
            BenchMode::Vr => {
                self.panels.way_back(Some(Around::QuickMenu), &mut places);
                self.panels.takeover_place = Some(vr::sheet_place(Zone::Takeover));
                self.panels.back_place = Some(vr::sheet_place(Zone::SheetBack));
                self.panels.view_taken = false;
            }
            BenchMode::Desktop => {
                (self.panels.takeover_place, self.panels.back_place) = zones::sheet_places(self.client, self.snap.settings.orbit.page_size(true));
                self.panels.hint_place = zones::place(Zone::SheetHint, self.client);
            }
        }
        self.panels.set_open(Some(Around::QuickMenu), places, &self.snap);
        if self.mode == BenchMode::Desktop {
            self.panels.follow_note(&self.snap);
        }
        self.panels.follow(&self.snap, 0);
        self.panels.menu_turn(&self.snap);
        if self.mode == BenchMode::Desktop {
            self.panels.set_pointing(false, !self.snap.settings.reduce_motion);
            self.panels.set_key_caps(false);
        }
        self.panels.hover(self.pointer);
        if self.mode == BenchMode::Desktop {
            self.hints.follow(Some(Around::QuickMenu), false);
            self.panels.set_hint(self.hints.now(Some(Around::QuickMenu), false));
        }
        if let Some(notches) = wheel_notches {
            self.panels.wheel(notches);
        }
        if let Some(up) = stick_up {
            self.panels.stick(up, dt, &self.snap);
        }
        // Advance springs AFTER this turn's scroll input (matching production desktop/VR input-to-present ordering).
        self.panels.step_springs(dt);
        if self.mode == BenchMode::Vr {
            let _ = self.panels.world_relay(crate::overlay::worlds::panel::Status { headset: true, ..Default::default() });
        }

        let mut sheet_painted = false;
        let mut sheet_presented = false;
        let mut copy_dur = Duration::ZERO;
        let mut present_dur = Duration::ZERO;
        let mut pixels_uploaded = 0u64;

        match self.mode {
            BenchMode::Desktop => {
                let windows = &mut self.windows;
                let dgpu = self.desktop_gpu.as_mut().expect("DesktopGpuSheet");
                let gpu_timer = &mut self.gpu_timer;
                let takeover_alpha = self.panels.takeover.as_ref().map_or(255, |p| desktop::placed_at(p, self.origin).2);
                let takeover_px = self.panels.takeover.as_ref().map_or([1, 1], |p| p.px);
                let force_takeover = dgpu.window().is_none_or(|w| w.size() != takeover_px || !w.has_frame());
                let mut back_painted = false;
                let mut takeover_painted = false;
                let sheet_drawn = self
                    .panels
                    .paint_desktop_gpu(
                        &self.snap,
                        takeover_alpha,
                        force_takeover,
                        |panel, changed| {
                            if panel.zone == Zone::SheetBack {
                                back_painted = true;
                            }
                            let [w, h] = panel.px;
                            let win = windows.entry(panel.zone).and_modify(|existing| {
                                let [ew, eh] = existing.size();
                                if ew != w || eh != h {
                                    *existing = PanelWindow::new(w, h, false).expect("bench PanelWindow recreate");
                                }
                            });
                            let win = match win {
                                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                                std::collections::hash_map::Entry::Vacant(e) => e.insert(PanelWindow::new(w, h, false).expect("bench PanelWindow")),
                            };
                            let t = Instant::now();
                            win.picture(panel.pixels(), changed);
                            copy_dur += t.elapsed();
                        },
                        |canvas, frame, post| {
                            takeover_painted = true;
                            let t = Instant::now();
                            // End the GPU timestamp query BEFORE `Present(0, 0)` so the query captures pure D3D11
                            // upload + raster + post-pass time and flushes with `Present` rather than spanning into
                            // the next frame's command buffer.
                            let q = gpu_timer.as_mut().and_then(GpuTimer::begin);
                            let res = dgpu.render_sheet_only(canvas, frame, post, false);
                            let drew = matches!(res, Ok(true));
                            if let Some(timer) = gpu_timer.as_mut() {
                                timer.end(q, drew);
                            }
                            let drew = res?;
                            if drew {
                                dgpu.present_sheet()?;
                            }
                            present_dur += t.elapsed();
                            Ok(drew)
                        },
                    )
                    .expect("bench desktop GPU sheet");
                sheet_painted = back_painted || takeover_painted;
                if sheet_drawn {
                    sheet_presented = true;
                }
                let showing: Vec<(Zone, POINT, u8)> = self.panels.all().filter(|p| p.painted && p.shown).map(|p| desktop::placed_at(p, self.origin)).collect();
                for (zone, at, alpha) in &showing {
                    if *zone == Zone::Takeover {
                        if let Some(win) = dgpu.window_mut() {
                            let t = Instant::now();
                            let _ = win.place(*at, *alpha);
                            present_dur += t.elapsed();
                        }
                        continue;
                    }
                    if let Some(win) = self.windows.get_mut(zone) {
                        let t = Instant::now();
                        let did = win.place_if_changed(*at, *alpha);
                        let dt_place = t.elapsed();
                        if did {
                            present_dur += dt_place;
                            let [w, h] = win.size();
                            pixels_uploaded += u64::from(w) * u64::from(h);
                        }
                    }
                }
                for (zone, win) in &mut self.windows {
                    if *zone == Zone::Takeover || !showing.iter().any(|(z, _, _)| z == zone) {
                        win.hide();
                    }
                }
            }
            BenchMode::Vr => {
                let page_top = self
                    .panels
                    .all()
                    .find(|p| p.zone == Zone::SheetBack)
                    .zip(self.panels.takeover.as_ref())
                    .and_then(|(b, p)| vr::page_row(b, p));
                let (gpu, vr_sheet, gpu_timer, handles) = (&mut self.gpu, &mut self.vr_gpu_sheet, &mut self.gpu_timer, &mut self.handles);
                if let (Some(top), Some(textures), Some(sheet_gpu)) = (page_top, gpu.as_mut(), vr_sheet.as_mut()) {
                    // Start one GPU timestamp query covering both sheet updates and the final compose pass,
                    // ending inside `render_target` right BEFORE `OverlayTextures::render_target` calls `Flush()`.
                    let q = gpu_timer.as_mut().and_then(GpuTimer::begin);
                    let updated = self
                        .panels
                        .paint_vr_gpu(
                            &self.snap,
                            top,
                            |panel, changed| {
                                if matches!(panel.zone, Zone::SheetBack | Zone::Takeover) {
                                    return;
                                }
                                let px = u64::from(changed[2].saturating_sub(changed[0])) * u64::from(changed[3].saturating_sub(changed[1]));
                                pixels_uploaded += px;
                                let next = handles.len() as orbiters_openvr::OverlayHandle + 1;
                                let handle = *handles.entry(panel.zone).or_insert(next);
                                let _ = textures.write_part(handle, panel.pixels(), panel.px[0], panel.px[1], changed);
                            },
                            sheet_gpu,
                        )
                        .expect("bench VR GPU sheet");
                    if let Some((compose_top, back_px)) = updated {
                        sheet_painted = true;
                        let next = handles.len() as orbiters_openvr::OverlayHandle + 1;
                        let handle = *handles.entry(Zone::SheetBack).or_insert(next);
                        let t_comp = Instant::now();
                        let mut q_slot = q;
                        let res = textures.render_target(handle, back_px[0], back_px[1], |_, _, dst| {
                            let r = sheet_gpu.compose_vr_sheet(dst, compose_top);
                            if let Some(timer) = gpu_timer.as_mut() {
                                timer.end(q_slot.take(), r.is_ok());
                            }
                            r
                        });
                        if q_slot.is_some() {
                            if let Some(timer) = gpu_timer.as_mut() {
                                timer.end(q_slot, false);
                            }
                        }
                        let _ = res.expect("bench VR render_target");
                        present_dur += t_comp.elapsed();
                        sheet_presented = true;
                    } else if let Some(timer) = gpu_timer.as_mut() {
                        timer.end(q, false);
                    }
                }
            }
        }

        let main_phases = crate::overlay::paint_phases(false);
        let turn_dur = turn_start.elapsed();
        TurnOutcome {
            painted: sheet_painted,
            presented: sheet_presented,
            presented_at: Instant::now(),
            main_phases,
            copy_dur,
            present_dur,
            turn_dur,
            pixels: pixels_uploaded,
        }
    }

    fn hide_all(&mut self) {
        for win in self.windows.values_mut() {
            win.hide();
        }
        if let Some(dgpu) = self.desktop_gpu.as_mut() {
            dgpu.hide_and_clear();
        }
        if let Some(vr_sheet) = self.vr_gpu_sheet.as_mut() {
            vr_sheet.clear_caches();
        }
    }

    fn sleep_paced(&mut self, turn_begin: Instant, animating: bool) {
        let decision = self.pacer.step(animating, false, Instant::now());
        let wait = decision.interval.saturating_sub(turn_begin.elapsed());
        self.timer.sleep(wait, decision.high_res);
    }

    fn run_phase_scroll(&mut self, sheet: BenchSheet, seconds: f64, gpu_load: Option<&GpuLoad>) -> PhaseSummary {
        self.reset_scroll();
        self.settle_warmup();
        let start = Instant::now();
        let cpu_start = process_cpu_secs();
        let gpu_load_start = gpu_load.map(GpuLoad::count);
        let mut last_turn = start;
        let mut next_wheel = start;
        let wheel_period = Duration::from_secs_f64(1.0 / WHEEL_HZ);
        let mut going_down = true;
        let mut last_presented: Option<Instant> = None;
        let mut pending_input_at: Option<Instant> = None;
        let mut frames = Vec::new();
        let (mut turns, mut paints, mut presents, mut pixels_total) = (0u64, 0u64, 0u64, 0u64);
        self.pacer.reset();

        while start.elapsed().as_secs_f64() < seconds {
            let turn_begin = Instant::now();
            let dt = turn_begin.duration_since(last_turn).as_secs_f32().clamp(0.0005, 0.1);
            last_turn = turn_begin;

            let (scroll_now, max_scroll) = self.current_scroll();
            let target_now = self.target_scroll();
            let check = if self.mode == BenchMode::Desktop { target_now } else { scroll_now };
            if max_scroll > 400.0 {
                if going_down && check >= max_scroll - 300.0 {
                    going_down = false;
                } else if !going_down && check <= 300.0 {
                    going_down = true;
                }
            }
            let dir = if going_down { -1.0f32 } else { 1.0f32 };

            let (mut wheel_notches, mut stick_up) = (None, None);
            match self.mode {
                BenchMode::Desktop => {
                    let mut steps = 0u32;
                    while next_wheel <= turn_begin {
                        steps += 1;
                        next_wheel += wheel_period;
                    }
                    if steps > 0 {
                        // Cap accumulated notches per wake so slow frames still move cleanly without instantly slamming an end.
                        wheel_notches = Some(dir * (steps.min(2) as f32));
                        pending_input_at.get_or_insert(turn_begin);
                    }
                }
                BenchMode::Vr => {
                    stick_up = Some(dir);
                    pending_input_at.get_or_insert(turn_begin);
                }
            }

            let out = self.one_turn(dt, wheel_notches, stick_up);
            turns += 1;
            paints += u64::from(out.painted);
            pixels_total += out.pixels;

            if out.presented {
                presents += 1;
                let interval_ms = last_presented.map_or(0.0, |prev| ms(out.presented_at.saturating_duration_since(prev)));
                let input_to_present_ms = pending_input_at.take().map_or(0.0, |inp| ms(out.presented_at.saturating_duration_since(inp)));
                let phases = out.main_phases;
                let worker_ms = 0.0;
                if last_presented.is_some() {
                    frames.push(FrameRecord {
                        at_ms: ms(out.presented_at.saturating_duration_since(start)),
                        interval_ms,
                        input_to_present_ms,
                        scroll: self.current_scroll().0,
                        facts_ms: ms(phases.facts),
                        layout_ms: ms(phases.text),
                        tess_ms: ms(phases.tessellation),
                        raster_ms: ms(phases.raster),
                        finish_ms: ms(phases.finish),
                        copy_ms: ms(out.copy_dur),
                        present_ms: ms(out.present_dur),
                        turn_ms: ms(out.turn_dur),
                        worker_ms,
                        pixels: out.pixels,
                    });
                }
                last_presented = Some(out.presented_at);
            }

            let animating = self.panels.animating() || out.presented;
            self.sleep_paced(turn_begin, animating);
        }

        let wall_s = start.elapsed().as_secs_f64();
        let cpu_ms_per_s = (process_cpu_secs() - cpu_start).max(0.0) * 1000.0 / wall_s.max(0.001);
        let (gpu_ms_per_s, gpu_frame_p50_ms) = self.take_gpu_stats(wall_s);
        let gpu_load_fps = gpu_load.zip(gpu_load_start).map(|(g, s)| g.count().saturating_sub(s) as f64 / wall_s.max(0.001));
        PhaseSummary {
            mode: self.mode.name(),
            sheet: sheet.name(),
            phase: if self.mode == BenchMode::Desktop { "wheel-120hz" } else { "stick-scroll" },
            wall_s,
            turns,
            paints,
            presents,
            pixels_total,
            cpu_ms_per_s,
            gpu_ms_per_s,
            gpu_frame_p50_ms,
            gpu_load_fps,
            frames,
        }
    }

    fn run_phase_fling(&mut self, sheet: BenchSheet, gpu_load: Option<&GpuLoad>) -> PhaseSummary {
        self.reset_scroll();
        self.settle_warmup();
        let start = Instant::now();
        let cpu_start = process_cpu_secs();
        let gpu_load_start = gpu_load.map(GpuLoad::count);
        let mut last_turn = start;
        let mut last_presented: Option<Instant> = None;
        let mut pending_input_at: Option<Instant> = Some(start);
        let mut frames = Vec::new();
        let (mut turns, mut paints, mut presents, mut pixels_total) = (0u64, 0u64, 0u64, 0u64);
        self.pacer.reset();

        self.inject_fling(3200.0);
        let mut quiet = 0u32;
        while start.elapsed().as_secs_f64() < 2.5 {
            let turn_begin = Instant::now();
            let dt = turn_begin.duration_since(last_turn).as_secs_f32().clamp(0.0005, 0.1);
            last_turn = turn_begin;
            let before = self.current_scroll().0;
            let out = self.one_turn(dt, None, None);
            let after = self.current_scroll().0;
            if (after - before).abs() > 0.01 {
                pending_input_at.get_or_insert(turn_begin);
            }
            turns += 1;
            paints += u64::from(out.painted);
            pixels_total += out.pixels;
            if out.presented {
                presents += 1;
                let interval_ms = last_presented.map_or(0.0, |prev| ms(out.presented_at.saturating_duration_since(prev)));
                let input_to_present_ms = pending_input_at.take().map_or(0.0, |inp| ms(out.presented_at.saturating_duration_since(inp)));
                let phases = out.main_phases;
                let worker_ms = 0.0;
                if last_presented.is_some() {
                    frames.push(FrameRecord {
                        at_ms: ms(out.presented_at.saturating_duration_since(start)),
                        interval_ms,
                        input_to_present_ms,
                        scroll: after,
                        facts_ms: ms(phases.facts),
                        layout_ms: ms(phases.text),
                        tess_ms: ms(phases.tessellation),
                        raster_ms: ms(phases.raster),
                        finish_ms: ms(phases.finish),
                        copy_ms: ms(out.copy_dur),
                        present_ms: ms(out.present_dur),
                        turn_ms: ms(out.turn_dur),
                        worker_ms,
                        pixels: out.pixels,
                    });
                }
                last_presented = Some(out.presented_at);
                quiet = 0;
            } else if !self.panels.gliding() && !self.panels.busy() && (after - before).abs() < 0.01 {
                quiet += 1;
                if quiet >= 10 {
                    break;
                }
            } else {
                quiet = 0;
            }
            let animating = self.panels.animating() || out.presented;
            self.sleep_paced(turn_begin, animating);
        }

        let wall_s = start.elapsed().as_secs_f64();
        let cpu_ms_per_s = (process_cpu_secs() - cpu_start).max(0.0) * 1000.0 / wall_s.max(0.001);
        let (gpu_ms_per_s, gpu_frame_p50_ms) = self.take_gpu_stats(wall_s);
        let gpu_load_fps = gpu_load.zip(gpu_load_start).map(|(g, s)| g.count().saturating_sub(s) as f64 / wall_s.max(0.001));
        PhaseSummary {
            mode: self.mode.name(),
            sheet: sheet.name(),
            phase: "fling",
            wall_s,
            turns,
            paints,
            presents,
            pixels_total,
            cpu_ms_per_s,
            gpu_ms_per_s,
            gpu_frame_p50_ms,
            gpu_load_fps,
            frames,
        }
    }

    fn run_phase_rest(&mut self, sheet: BenchSheet, gpu_load: Option<&GpuLoad>) -> PhaseSummary {
        self.settle_warmup();
        let start = Instant::now();
        let cpu_start = process_cpu_secs();
        let gpu_load_start = gpu_load.map(GpuLoad::count);
        let mut last_turn = start;
        let (mut turns, mut paints, mut presents, mut pixels_total) = (0u64, 0u64, 0u64, 0u64);
        self.pacer.reset();
        while start.elapsed().as_secs_f64() < REST_SECS {
            let turn_begin = Instant::now();
            let dt = turn_begin.duration_since(last_turn).as_secs_f32().clamp(0.0005, 0.1);
            last_turn = turn_begin;
            let out = self.one_turn(dt, None, None);
            turns += 1;
            paints += u64::from(out.painted);
            presents += u64::from(out.presented);
            pixels_total += out.pixels;
            let animating = self.panels.animating() || out.presented;
            self.sleep_paced(turn_begin, animating);
        }
        let wall_s = start.elapsed().as_secs_f64();
        let cpu_ms_per_s = (process_cpu_secs() - cpu_start).max(0.0) * 1000.0 / wall_s.max(0.001);
        let (gpu_ms_per_s, gpu_frame_p50_ms) = self.take_gpu_stats(wall_s);
        let gpu_load_fps = gpu_load.zip(gpu_load_start).map(|(g, s)| g.count().saturating_sub(s) as f64 / wall_s.max(0.001));
        PhaseSummary {
            mode: self.mode.name(),
            sheet: sheet.name(),
            phase: "rest",
            wall_s,
            turns,
            paints,
            presents,
            pixels_total,
            cpu_ms_per_s,
            gpu_ms_per_s,
            gpu_frame_p50_ms,
            gpu_load_fps,
            frames: Vec::new(),
        }
    }

    fn take_gpu_stats(&mut self, wall_s: f64) -> (Option<f64>, Option<f64>) {
        let Some(timer) = self.gpu_timer.as_mut() else { return (None, None) };
        let samples = timer.take_samples();
        if samples.is_empty() {
            return (Some(0.0), Some(0.0));
        }
        let total_ms: f64 = samples.iter().sum();
        let (_, p50, _, _, _) = stats(samples);
        (Some(total_ms / wall_s.max(0.001)), Some(p50))
    }
}

struct TurnOutcome {
    painted: bool,
    presented: bool,
    presented_at: Instant,
    main_phases: crate::overlay::PaintPhases,
    copy_dur: Duration,
    present_dur: Duration,
    turn_dur: Duration,
    pixels: u64,
}

fn format_report(client: Vec2, origin: Pos2, gpu_baseline: Option<(&str, f64)>, summaries: &[PhaseSummary]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Overlay Scroll Frame Rate Benchmark\n");
    let _ = writeln!(out, "- Desktop client size: {}x{}, window origin: ({}, {})", client.x as u32, client.y as u32, origin.x as i32, origin.y as i32);
    let _ = writeln!(out, "- Build profile: {}", if cfg!(debug_assertions) { "debug" } else { "release" });
    if let Some((adapter, fps)) = gpu_baseline {
        let _ = writeln!(out, "- Concurrent GPU load baseline ({adapter}): **{fps:.1} fps**");
    }
    let _ = writeln!(out, "\n## Scroll & Fling Frame Timing\n");
    let _ = writeln!(
        out,
        "| mode | sheet | phase | wall s | presents | eff FPS | interval mean / p50 / p95 / p99 / max (ms) | in->present p50 / p95 / max (ms) | CPU ms/s | GPU ms/s | MP/s | gpu-load FPS |"
    );
    let _ = writeln!(out, "|---|---|---|---:|---:|---:|---|---|---:|---:|---:|---:|");
    for s in summaries.iter().filter(|s| s.phase != "rest") {
        let eff_fps = s.presents as f64 / s.wall_s.max(0.001);
        let (im, ip50, ip95, ip99, imax) = stats(s.frames.iter().map(|f| f.interval_ms).collect());
        let (_, lp50, lp95, _, lmax) = stats(s.frames.iter().map(|f| f.input_to_present_ms).collect());
        let gpu_col = match (s.gpu_ms_per_s, s.gpu_frame_p50_ms) {
            (Some(v), Some(p)) => format!("{v:.2} ({p:.3}/f)"),
            (Some(v), None) => format!("{v:.2}"),
            _ => "-".into(),
        };
        let load_col = s.gpu_load_fps.map_or("-".into(), |v| format!("{v:.1}"));
        let mp_s = s.pixels_total as f64 / 1e6 / s.wall_s.max(0.001);
        let _ = writeln!(
            out,
            "| {} | {} | {} | {:.2} | {} | {:.1} | {:.2} / {:.2} / {:.2} / {:.2} / {:.2} | {:.2} / {:.2} / {:.2} | {:.1} | {} | {:.1} | {} |",
            s.mode, s.sheet, s.phase, s.wall_s, s.presents, eff_fps, im, ip50, ip95, ip99, imax, lp50, lp95, lmax, s.cpu_ms_per_s, gpu_col, mp_s, load_col
        );
    }

    let _ = writeln!(out, "\n## Per-Frame Stage Breakdown (p50 / p95 ms)\n");
    let _ = writeln!(out, "| mode | sheet | phase | facts | layout | tess | raster | finish | copy | present | turn | worker |");
    let _ = writeln!(out, "|---|---|---|---|---|---|---|---|---|---|---|---|");
    for s in summaries.iter().filter(|s| s.phase != "rest" && !s.frames.is_empty()) {
        let pair = |f: fn(&FrameRecord) -> f64| -> String {
            let (_, p50, p95, _, _) = stats(s.frames.iter().map(f).collect());
            format!("{p50:.2} / {p95:.2}")
        };
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            s.mode,
            s.sheet,
            s.phase,
            pair(|r| r.facts_ms),
            pair(|r| r.layout_ms),
            pair(|r| r.tess_ms),
            pair(|r| r.raster_ms),
            pair(|r| r.finish_ms),
            pair(|r| r.copy_ms),
            pair(|r| r.present_ms),
            pair(|r| r.turn_ms),
            pair(|r| r.worker_ms),
        );
    }

    let _ = writeln!(out, "\n## At Rest (2.0 s)\n");
    let _ = writeln!(out, "| mode | sheet | turns/s | paints | presents | MP/s | CPU ms/s | GPU ms/s | gpu-load FPS |");
    let _ = writeln!(out, "|---|---|---:|---:|---:|---:|---:|---:|---:|");
    for s in summaries.iter().filter(|s| s.phase == "rest") {
        let gpu_col = match (s.gpu_ms_per_s, s.gpu_frame_p50_ms) {
            (Some(v), Some(p)) => format!("{v:.2} ({p:.3}/f)"),
            (Some(v), None) => format!("{v:.2}"),
            _ => "-".into(),
        };
        let load_col = s.gpu_load_fps.map_or("-".into(), |v| format!("{v:.1}"));
        let _ = writeln!(
            out,
            "| {} | {} | {:.1} | {} | {} | {:.2} | {:.1} | {} | {} |",
            s.mode,
            s.sheet,
            s.turns as f64 / s.wall_s.max(0.001),
            s.paints,
            s.presents,
            s.pixels_total as f64 / 1e6 / s.wall_s.max(0.001),
            s.cpu_ms_per_s,
            gpu_col,
            load_col
        );
    }
    out
}

fn write_csv(dir: &Path, s: &PhaseSummary) -> anyhow::Result<()> {
    if s.frames.is_empty() {
        return Ok(());
    }
    let mut csv = String::from("at_ms,interval_ms,input_to_present_ms,scroll,facts_ms,layout_ms,tess_ms,raster_ms,finish_ms,copy_ms,present_ms,turn_ms,worker_ms,pixels\n");
    for f in &s.frames {
        let _ = writeln!(
            csv,
            "{:.3},{:.3},{:.3},{:.2},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{}",
            f.at_ms, f.interval_ms, f.input_to_present_ms, f.scroll, f.facts_ms, f.layout_ms, f.tess_ms, f.raster_ms, f.finish_ms, f.copy_ms, f.present_ms, f.turn_ms, f.worker_ms, f.pixels
        );
    }
    std::fs::write(dir.join(format!("frames-{}-{}-{}.csv", s.mode, s.sheet, s.phase)), csv)?;
    Ok(())
}

/// The made-up moment the bench's sheets show, from its settings (the screenshots' `idle_snapshot`).
pub type Idle = fn(&Settings, &[orbiters_core::bundle::SessionSummary]) -> Snapshot;

/// `--orbit-scroll-bench`. `idle` and `backend` are the screenshots' made-up moment and their backend that does nothing: `main` hands
/// them in, the developers' tools being above the overlay.
pub fn run(args: &[String], idle: Idle, backend: crate::backend::Ctl) -> anyhow::Result<()> {
    desktop::init_dpi_and_winrt();
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let out_dir = value("--out").map(PathBuf::from);
    let only = value("--only");
    let seconds: f64 = value("--seconds").and_then(|v| v.parse().ok()).unwrap_or(5.0);
    let client = match value("--size") {
        Some(s) => {
            let (w, h) = s.split_once('x').context("--size <w>x<h>")?;
            vec2(w.parse()?, h.parse()?)
        }
        None => vec2(2560.0, 1440.0),
    };
    // Default origin places an 80x80 click-through corner of the sheet inside the bottom-right of the monitor
    // so DWM composites the window without covering or stealing focus from the user's desktop.
    let origin = match value("--origin") {
        Some(s) => {
            let (x, y) = s.split_once(',').context("--origin <x>,<y>")?;
            pos2(x.parse()?, y.parse()?)
        }
        None => pos2(client.x * 0.775 - 80.0, client.y * 0.775 - 80.0),
    };
    let sheets: Vec<BenchSheet> = match value("--sheets") {
        Some(list) => list.split(',').filter_map(BenchSheet::parse).collect(),
        None => BenchSheet::all().to_vec(),
    };
    anyhow::ensure!(!sheets.is_empty(), "no valid sheets selected");
    let use_gpu_load = args.iter().any(|a| a == "--gpu-load");

    // Synchronously generate the still sheet background before measuring so warmup is deterministic.
    super::ground::make_at_once(true);
    let roots = orbiters_core::paths::roots().context("scroll bench requires private harness roots")?;
    let scratch = roots.config.parent().context("private root")?.to_path_buf();
    for sub in ["config", "local", "cache", "documents", "sessions"] {
        std::fs::create_dir_all(scratch.join(sub))?;
    }
    let pics = ensure_pictures(&scratch.join("pictures"))?;
    let _ = BENCH_PICTURES.set(pics);

    let gpu_load = if use_gpu_load { Some(GpuLoad::start()?) } else { None };
    let gpu_baseline = if let Some(load) = &gpu_load {
        let f0 = load.count();
        let t0 = Instant::now();
        std::thread::sleep(Duration::from_secs(3));
        let fps = load.count().saturating_sub(f0) as f64 / t0.elapsed().as_secs_f64();
        Some((load.adapter_name.clone(), fps))
    } else {
        None
    };

    let mut summaries = Vec::new();
    for mode in [BenchMode::Desktop, BenchMode::Vr] {
        if only.as_deref().is_some_and(|o| o != mode.name()) {
            continue;
        }
        let mut rig = BenchRig::new(mode, client, origin, &scratch, idle, backend.clone())?;
        for &sheet in &sheets {
            rig.open_sheet(sheet);
            summaries.push(rig.run_phase_scroll(sheet, seconds, gpu_load.as_ref()));
            summaries.push(rig.run_phase_fling(sheet, gpu_load.as_ref()));
            summaries.push(rig.run_phase_rest(sheet, gpu_load.as_ref()));
        }
        rig.hide_all();
    }

    let report = format_report(client, origin, gpu_baseline.as_ref().map(|(n, f)| (n.as_str(), *f)), &summaries);
    if let Some(dir) = &out_dir {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join("report.md"), &report)?;
        for s in &summaries {
            write_csv(dir, s)?;
        }
    }
    println!("{report}");
    Ok(())
}
