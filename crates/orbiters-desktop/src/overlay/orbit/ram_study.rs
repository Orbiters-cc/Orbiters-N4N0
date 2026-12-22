//! `orbiters-desktop --ram-study --mode desktop|vr|vr-software|isolate|render-ground [--isolate <name>] [--pause] [--out <json>]`
//!
//! Measurement harness + runtime-toggled (`ORBITERS_RAM_CUTS`) prototype evaluator for batch 1213 `ram-study`.
//! Drives the real desktop-overlay and VR-overlay code paths through typical states using purely synthetic data
//! in private isolated folders (`harness::PRIVATE`).
//! Never touches real user folders, never connects to the network, never launches VRChat or SteamVR,
//! and positions desktop test windows off-screen so the user's desktop is never disturbed.

#![cfg(all(windows, feature = "ram-study"))]

use super::desk_shared::Hints;
use super::desktop::{self, DesktopGpuSheet, Gpu as LookerGpu, PanelWindow};
use super::gpu_sheet::GpuSheetRenderer;
use super::panels::{self, Action, Sheet};
use super::vr;
use super::zones::{self, Around, Zone};
use super::{faces, ground, LoadedRecent, Panel, Panels};
use crate::overlay::Canvas;
use crate::state::Snapshot;
use anyhow::Context as _;
use egui::{pos2, vec2, Color32, ColorImage, Pos2, Vec2};
use orbiters_core::appearance::{AppearanceSettings, Background};
use orbiters_core::launcher::{
    Friend, FriendGroup, GroupKind, InstanceAccess, Place, Platform, Presence, Rank, Source, Status, Whereabouts,
};
use orbiters_core::settings::Settings;
use std::collections::HashMap;
use std::io::{BufRead, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Query, ID3D11Texture2D, D3D11_ASYNC_GETDATA_DONOTFLUSH,
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ, D3D11_QUERY_DATA_TIMESTAMP_DISJOINT,
    D3D11_QUERY_DESC, D3D11_QUERY_TIMESTAMP, D3D11_QUERY_TIMESTAMP_DISJOINT, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};

pub type Idle = fn(&Settings, &[orbiters_core::bundle::SessionSummary]) -> Snapshot;

const WORLDS_COUNT: usize = 120;
/// Realistic thumbnail budget for Worlds matching production `PICTURES_HOLD = 24 MB` (27 x 640x360x4 = 23.7 MB).
const WORLDS_THUMBS_CAP: usize = 27;
const FRIENDS_COUNT: usize = 200;
const HISTORY_COUNT: usize = 120;
const PICTURES_COUNT: usize = 120;
const UNIQUE_PICTURES: usize = 60;

const OFFSCREEN_ORIGIN: Pos2 = pos2(-16000.0, -16000.0);
const CLIENT_1080P: Vec2 = vec2(1920.0, 1080.0);

static STUDY_PICTURES: OnceLock<Vec<(PathBuf, u64)>> = OnceLock::new();

// --------------------------------------------------------------------------------------------- what the study's prototype switched

/// The study's prototype switched its cuts at run time (`ORBITERS_RAM_CUTS`); the cuts taken are now the shipped code, and the ones not taken are off. This
/// measures the app as it is (`ORBITERS_OVERLAY_RAM_BEFORE=1`: as before batch 1213). Kept only so the harness's own branches still read.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RamCuts {
    pub shared_d3d11: bool,
    pub gpu_sheet_back: bool,
    pub shared_panel_ctx: bool,
    pub evict_caches: bool,
}

pub(crate) fn cuts() -> RamCuts {
    RamCuts::default()
}

pub(crate) fn shared_panel_ctx() -> egui::Context {
    static CTX: OnceLock<egui::Context> = OnceLock::new();
    CTX.get_or_init(|| {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        ctx
    })
    .clone()
}

// --------------------------------------------------------------------------------------------- telemetry emitter

#[cfg(not(test))]
fn alloc_json() -> serde_json::Value {
    crate::ram_alloc::snapshot_json(80)
}

#[cfg(test)]
fn alloc_json() -> serde_json::Value {
    serde_json::json!({ "trace": false })
}

fn own_sample_json() -> serde_json::Value {
    let s = crate::perf::own::now();
    serde_json::json!({
        "working_mb": s.working,
        "commit_mb": s.commit,
        "graphics_mb": s.graphics,
        "private_working_mb": s.private_working,
        "heap_used_mb": s.heap_used,
        "heap_committed_mb": s.heap_committed,
    })
}

struct Emitter {
    pause: bool,
    records: Vec<serde_json::Value>,
    stdin: std::io::Stdin,
}

impl Emitter {
    fn new(pause: bool) -> Self {
        Self { pause, records: Vec::new(), stdin: std::io::stdin() }
    }

    fn checkpoint(&mut self, name: &str, details: serde_json::Value) {
        let rec = serde_json::json!({
            "checkpoint": name,
            "pid": std::process::id(),
            "own": own_sample_json(),
            "alloc": alloc_json(),
            "details": details,
        });
        let line = serde_json::to_string(&rec).unwrap_or_else(|_| "{}".into());
        println!("RAM_STUDY_CHECKPOINT {line}");
        let _ = std::io::stdout().flush();
        self.records.push(rec);
        if self.pause {
            let mut buf = String::new();
            let _ = self.stdin.lock().read_line(&mut buf);
        }
    }

    fn write_out(&self, out: Option<&Path>) -> anyhow::Result<()> {
        if let Some(path) = out {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, serde_json::to_string_pretty(&self.records)?)?;
        }
        Ok(())
    }
}

// --------------------------------------------------------------------------------------------- synthetic fixtures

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
            let path = dir.join(format!("ram-study-{n:04}.png"));
            if !path.exists() {
                std::fs::hard_link(&out[n % UNIQUE_PICTURES].0, &path)?;
            }
            out.push((path, out[n % UNIQUE_PICTURES].1));
            continue;
        }
        let path = dir.join(format!("ram-study-{n:02}.png"));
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

fn study_recents_list(_sessions: &Path, _folders: &[PathBuf]) -> Vec<LoadedRecent> {
    const WORLDS: [&str; 6] = [
        "Sky Dream",
        "Rainy Skyline",
        "Pacific Dreams (Night)",
        "After The Rain",
        "Canine Test Lab",
        "Starlight Overlook",
    ];
    STUDY_PICTURES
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
                        taken,
                        modified: taken,
                        source: crate::worlds::Picture::Shot {
                            path: path.clone(),
                            size: *size,
                            width: crate::worlds::THUMB_WIDTH,
                        },
                        aspect: 16.0 / 9.0,
                        at: None,
                        video: None,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

fn populate_friends(snap: &mut Snapshot) {
    const WORLDS: [&str; 6] = ["Black Cat", "Sunset Bar", "Midnight Rooftop", "Rainy Loft", "Cozy Cabin", "Prism Udon"];
    const STATUS_LINES: [&str; 5] = ["Hanging out with friends", "Exploring new worlds", "Music & chill", "Working on an avatar", ""];
    snap.launcher.source = Source::SignedIn { user_id: "usr_study_owner".into(), name: "StudyUser".into() };
    snap.launcher.friends.clear();
    snap.launcher.groups.clear();
    let mut fav_ids = Vec::new();
    let mut in_game_ids = Vec::new();
    let mut web_ids = Vec::new();
    let mut offline_ids = Vec::new();
    for i in 0..FRIENDS_COUNT {
        let id = format!("usr_study_{i:04}");
        let (presence, status, whereabouts, platform) = if i < 60 {
            in_game_ids.push(id.clone());
            let place = Place {
                world_id: format!("wrld_study_{:03}", i % WORLDS.len()),
                world_name: WORLDS[i % WORLDS.len()].into(),
                world_picture: String::new(),
                instance_id: format!("{}~friends(usr_study_owner)~region(eu)", 10000 + i),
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
            look: orbiters_core::launcher::Look {
                icon: format!("https://study.local/avatar/{i:04}.png"),
                rank: Rank::TrustedUser,
                ..Default::default()
            },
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

fn world_entries_and_images(thumb_cap: usize) -> (Vec<crate::overlay::worlds::catalog::Entry>, Vec<ColorImage>) {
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
    let entries = crate::overlay::worlds::catalog::parse(&serde_json::json!({"previews": previews}).to_string()).expect("study world fixtures");
    // Production `Worlds.pictures` is capped at `PICTURES_HOLD = 24 MB` (~27 640x360 thumbnails).
    let images = (0..entries.len().min(thumb_cap)).map(|i| make_synth_image(i, 640, 360)).collect();
    (entries, images)
}

fn make_synth_faces() -> faces::Faces {
    let loader: faces::Loader = Arc::new(|job, deliver| {
        let seed: usize = job.user.bytes().fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
        deliver(Some(make_synth_image(seed, 128, 128)), false);
    });
    faces::Faces::with_loader(loader)
}

fn panels_stats(panels: &Panels) -> serde_json::Value {
    let mut active_px = 0usize;
    let mut active_atlas = 0usize;
    let mut active_sw_tex = 0usize;
    let mut active_sw_tex_n = 0usize;
    let mut active_out = 0usize;
    for p in panels.all() {
        let (px_b, tex_b, tex_n) = p.canvas.ram_sw_stats();
        active_px += px_b;
        active_atlas += p.canvas.atlas_bytes();
        active_sw_tex += tex_b;
        active_sw_tex_n += tex_n;
        active_out += p.out.capacity();
    }
    let rested_count = panels.rested.len();
    let rested_bytes: usize = panels.rested.iter().map(|r| r.panel.bytes()).sum();
    let rested_atlas: usize = panels.rested.iter().map(|r| r.panel.canvas.atlas_bytes()).sum();
    let rested_sw_tex: usize = panels.rested.iter().map(|r| r.panel.canvas.ram_sw_stats().1).sum();
    let (stage_px, stage_sw_tex, stage_sw_tex_n) = panels.stage.canvas.ram_sw_stats();
    let stage_atlas = panels.stage.canvas.atlas_bytes();
    let stage_cache_count = panels.stage.cache.len();
    let stage_cache_bytes: usize = panels.stage.cache.iter().map(|f| f.bytes()).sum();
    let stage_retired_bytes: usize = panels.stage.retired.iter().map(|f| f.bytes()).sum();
    let recents_loaded = panels.recents.loaded.len();
    let recents_with_img = panels.recents.loaded.iter().filter(|r| r.image.is_some()).count();
    let recents_img_bytes: usize = panels
        .recents
        .loaded
        .iter()
        .filter_map(|r| r.image.as_ref())
        .map(|img| img.pixels.len() * 4)
        .sum();
    let (faces_count, faces_bytes) = panels.faces.as_ref().map_or((0, 0), faces::Faces::ram_stats);
    let (ground_count, ground_bytes) = ground::ram_stats();
    serde_json::json!({
        "active_panels": panels.list.len() + usize::from(panels.takeover.is_some()),
        "has_takeover": panels.takeover.is_some(),
        "active_sw_pixels_bytes": active_px,
        "active_out_bytes": active_out,
        "active_atlas_bytes": active_atlas,
        "active_sw_textures_bytes": active_sw_tex,
        "active_sw_textures_count": active_sw_tex_n,
        "rested_count": rested_count,
        "rested_reported_bytes": rested_bytes,
        "rested_atlas_bytes": rested_atlas,
        "rested_sw_textures_bytes": rested_sw_tex,
        "stage_async_pages": panels.stage.async_pages,
        "stage_sw_pixels_bytes": stage_px,
        "stage_atlas_bytes": stage_atlas,
        "stage_sw_textures_bytes": stage_sw_tex,
        "stage_sw_textures_count": stage_sw_tex_n,
        "stage_cache_count": stage_cache_count,
        "stage_cache_bytes": stage_cache_bytes,
        "stage_retired_bytes": stage_retired_bytes,
        "recents_loaded": recents_loaded,
        "recents_with_image": recents_with_img,
        "recents_image_bytes": recents_img_bytes,
        "faces_count": faces_count,
        "faces_bytes": faces_bytes,
        "ground_count": ground_count,
        "ground_bytes": ground_bytes,
        "worlds_open": panels.stage.worlds.is_some(),
    })
}

fn seed_youtube_thumbs(panels: &mut Panels) {
    for i in 0..UNIQUE_PICTURES.min(HISTORY_COUNT) {
        if i % 5 != 4 {
            panels.stage.host.put_picture(&format!("sample{i:05}"), make_synth_image(i, 320, 180));
        }
    }
}

/// Prototype cache eviction on sheet switch / close (when `evict_caches` is enabled).
fn evict_sheet_caches(panels: &mut Panels, keep_worlds: bool, keep_faces: usize, clear_menu_thumbs: bool) {
    if !keep_worlds {
        panels.stage.worlds = None;
    }
    if let Some(f) = panels.faces.as_mut() {
        f.ram_trim_to(keep_faces);
    }
    if clear_menu_thumbs {
        panels.stage.host = crate::menu_host::MenuHost::with_media(panels.stage.canvas.ctx().clone(), panels.media.clone())
            .holding(orbiters_n4n0::MenuHolder::Panels);
    }
}

fn release_small_panel_sw_textures(panels: &mut Panels) {
    for p in &mut panels.list {
        if p.zone != Zone::SheetBack {
            p.canvas.release_sw_textures();
        }
    }
}

// --------------------------------------------------------------------------------------------- Desktop mode

fn run_desktop(emitter: &mut Emitter, idle: Idle, backend: crate::backend::Ctl) -> anyhow::Result<()> {
    let c = cuts();
    // As `desktop::run` has it.
    if !crate::overlay::ram_before() {
        crate::worlds::keep_by_default(crate::overlay::PICTURES_HOLD);
    }
    desktop::init_dpi_and_winrt();

    let scratch = orbiters_core::paths::cache_dir().join("ram-study-desktop");
    let pics = ensure_pictures(&scratch.join("pictures"))?;
    let _ = STUDY_PICTURES.set(pics);

    let mut settings = Settings { sessions_dir: scratch.join("sessions"), picture_folders: Vec::new(), ..Settings::default() };
    settings.appearance = AppearanceSettings { background: Background::None, ..AppearanceSettings::default() };
    let mut snap_val = idle(&settings, &[]);
    populate_friends(&mut snap_val);
    let mut snap = Arc::new(snap_val);
    ground::follow_settings(&snap.settings);

    let mut panels = desktop::desktop_panels(backend);
    panels.recents.lister = Some(study_recents_list);
    panels.faces = Some(make_synth_faces());
    panels.history.stand_in(panels::history_sheet::sample(HISTORY_COUNT, 1_800_000_000));
    // Note: YouTube thumbnails are seeded only when opening YouTube (realistic idle!).

    let mut windows: HashMap<Zone, PanelWindow> = HashMap::new();
    let mut desktop_gpu: Option<DesktopGpuSheet> = None;
    let mut looker_gpu: Option<(LookerGpu, Vec<ID3D11Texture2D>)> = None;
    let mut hints = Hints::default();

    emitter.checkpoint(
        "desktop_idle_bare",
        serde_json::json!({
            "cuts": format!("{c:?}"),
            "panels": panels_stats(&panels),
            "panel_windows": 0,
            "panel_windows_dib_bytes": 0,
        }),
    );

    // Checkpoint 2: Looker creates its D3D11 device + 2 staging textures.
    {
        let lgpu = LookerGpu::new().map_err(|e| anyhow::anyhow!("LookerGpu: {e}"))?;
        let mut stagings = Vec::new();
        for (w, h) in [(256u32, 256u32), (160, 160)] {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w,
                Height: h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
            };
            let mut st: Option<ID3D11Texture2D> = None;
            unsafe { lgpu.device.CreateTexture2D(&desc, None, Some(&mut st)) }?;
            if let Some(t) = st {
                stagings.push(t);
            }
        }
        looker_gpu = Some((lgpu, stagings));
    }
    emitter.checkpoint(
        "desktop_idle_looker",
        serde_json::json!({
            "panels": panels_stats(&panels),
            "has_looker_gpu": looker_gpu.is_some(),
        }),
    );

    let step_desktop = |panels: &mut Panels,
                        snap: &Arc<Snapshot>,
                        windows: &mut HashMap<Zone, PanelWindow>,
                        desktop_gpu: &mut Option<DesktopGpuSheet>,
                        looker_gpu: &Option<(LookerGpu, Vec<ID3D11Texture2D>)>,
                        hints: &mut Hints,
                        around: Option<Around>,
                        wheel: Option<f32>,
                        turns: usize|
     -> anyhow::Result<()> {
        for _ in 0..turns {
            desktop::pump();
            let places = match around {
                Some(Around::QuickMenu) => zones::layout_as(Around::QuickMenu, CLIENT_1080P, false),
                Some(Around::Wheel) => zones::layout_as(Around::Wheel, CLIENT_1080P, false),
                Some(Around::Camera) => zones::layout_as(Around::Camera, CLIENT_1080P, false),
                None => Vec::new(),
            };
            (panels.takeover_place, panels.back_place) = zones::sheet_places(CLIENT_1080P, snap.settings.orbit.page_size(true));
            panels.hint_place = zones::place(Zone::SheetHint, CLIENT_1080P);
            panels.set_open(around, places, snap);
            panels.follow_note(snap);
            panels.follow(snap, 0);
            panels.menu_turn(snap);
            panels.set_pointing(false, false);
            panels.set_key_caps(false);
            hints.follow(around, false);
            panels.set_hint(hints.now(around, false));
            if let Some(n) = wheel {
                panels.wheel(n);
            }
            panels.step_springs(0.05);

            if panels.takeover.is_none() {
                if let Some(gpu) = desktop_gpu.as_mut() {
                    gpu.hide_and_clear();
                }
            } else if desktop_gpu.is_none() {
                let dgpu = if c.shared_d3d11 {
                    let lg = &looker_gpu.as_ref().expect("looker_gpu").0;
                    DesktopGpuSheet::with_gpu(lg.clone()).map_err(|e| anyhow::anyhow!("DesktopGpuSheet::with_gpu: {e}"))?
                } else {
                    DesktopGpuSheet::new().map_err(|e| anyhow::anyhow!("DesktopGpuSheet: {e}"))?
                };
                *desktop_gpu = Some(dgpu);
            }

            if panels.takeover.is_some() {
                let dgpu = desktop_gpu.as_mut().unwrap();
                if c.gpu_sheet_back {
                    // Prototype unified GPU SheetBack + Takeover into one DCompWindow (same compositor as VR!).
                    let page_top = panels
                        .all()
                        .find(|p| p.zone == Zone::SheetBack)
                        .zip(panels.takeover.as_ref())
                        .map(|(b, p)| {
                            vr::page_row(b, p).unwrap_or_else(|| {
                                let rows_a_unit = b.px[1] as f32 / b.placed.rect.height().max(1.0);
                                ((p.placed.rect.top() - b.placed.rect.top()) * rows_a_unit).round().max(0.0) as u32
                            })
                        })
                        .unwrap_or(0);
                    let updated = panels
                        .paint_vr_gpu(
                            snap,
                            page_top,
                            |panel, changed| {
                                if matches!(panel.zone, Zone::SheetBack | Zone::Takeover) {
                                    return;
                                }
                                let [w, h] = panel.px;
                                let win = windows.entry(panel.zone).and_modify(|existing| {
                                    if existing.size() != [w, h] {
                                        *existing = PanelWindow::new(w, h, false).expect("PanelWindow recreate");
                                    }
                                });
                                let win = match win {
                                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                                    std::collections::hash_map::Entry::Vacant(e) => e.insert(PanelWindow::new(w, h, false).expect("PanelWindow")),
                                };
                                win.picture(panel.pixels(), changed);
                            },
                            dgpu.renderer_mut(),
                        )
                        .map_err(|e| anyhow::anyhow!("desktop unified paint_vr_gpu: {e}"))?;
                    if let Some((compose_top, back_px)) = updated {
                        dgpu.render_composed_vr_style(back_px, compose_top, false)
                            .map_err(|e| anyhow::anyhow!("render_composed_vr_style: {e}"))?;
                    }
                } else {
                    let takeover_alpha = panels.takeover.as_ref().map_or(255, |p| desktop::placed_at(p, OFFSCREEN_ORIGIN).2);
                    let takeover_px = panels.takeover.as_ref().map_or([1, 1], |p| p.px);
                    let force = dgpu.window().is_none_or(|w| w.size() != takeover_px || !w.has_frame());
                    panels
                        .paint_desktop_gpu(
                            snap,
                            takeover_alpha,
                            force,
                            |panel, changed| {
                                let [w, h] = panel.px;
                                let win = windows.entry(panel.zone).and_modify(|existing| {
                                    if existing.size() != [w, h] {
                                        *existing = PanelWindow::new(w, h, false).expect("PanelWindow recreate");
                                    }
                                });
                                let win = match win {
                                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                                    std::collections::hash_map::Entry::Vacant(e) => e.insert(PanelWindow::new(w, h, false).expect("PanelWindow")),
                                };
                                win.picture(panel.pixels(), changed);
                            },
                            |canvas, frame, post| dgpu.render_and_present(canvas, frame, post, false),
                        )
                        .map_err(|e| anyhow::anyhow!("paint_desktop_gpu: {e}"))?;
                }
            } else {
                panels.paint(snap, |panel, changed| {
                    let [w, h] = panel.px;
                    let win = windows.entry(panel.zone).and_modify(|existing| {
                        if existing.size() != [w, h] {
                            *existing = PanelWindow::new(w, h, false).expect("PanelWindow recreate");
                        }
                    });
                    let win = match win {
                        std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                        std::collections::hash_map::Entry::Vacant(e) => e.insert(PanelWindow::new(w, h, false).expect("PanelWindow")),
                    };
                    win.picture(panel.pixels(), changed);
                });
            }

            if c.shared_panel_ctx && c.evict_caches {
                release_small_panel_sw_textures(panels);
            }

            let showing: Vec<(Zone, POINT, u8)> = panels.all().filter(|p| p.painted && p.shown).map(|p| desktop::placed_at(p, OFFSCREEN_ORIGIN)).collect();
            for (zone, at, alpha) in &showing {
                if *zone == Zone::Takeover || (c.gpu_sheet_back && *zone == Zone::SheetBack) {
                    if *zone == Zone::Takeover {
                        if let Some(w) = desktop_gpu.as_mut().and_then(DesktopGpuSheet::window_mut) {
                            let _ = w.place(*at, *alpha);
                        }
                    }
                    continue;
                }
                if let Some(w) = windows.get_mut(zone) {
                    w.place_if_changed(*at, *alpha);
                }
            }
            for (zone, w) in windows.iter_mut() {
                if *zone == Zone::Takeover || (c.gpu_sheet_back && *zone == Zone::SheetBack) || !showing.iter().any(|(z, _, _)| z == zone) {
                    w.hide();
                }
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        Ok(())
    };

    let win_stats = |windows: &HashMap<Zone, PanelWindow>, dgpu: &Option<DesktopGpuSheet>| -> serde_json::Value {
        let dib_bytes: usize = windows
            .values()
            .map(|w| {
                let [cw, ch] = w.size();
                (cw as usize) * (ch as usize) * 4
            })
            .sum();
        serde_json::json!({
            "panel_windows_count": windows.len(),
            "panel_windows_dib_bytes": dib_bytes,
            "desktop_gpu": dgpu.as_ref().map(DesktopGpuSheet::ram_stats),
        })
    };

    // Checkpoint 3: Quick Menu wing open
    step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, Some(Around::QuickMenu), None, 20)?;
    emitter.checkpoint(
        "desktop_quick_menu",
        serde_json::json!({ "panels": panels_stats(&panels), "windows": win_stats(&windows, &desktop_gpu) }),
    );

    // Checkpoint 4: All tools no-bg
    panels.open_sheet(Sheet::All, "All tools", &snap);
    step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, Some(Around::QuickMenu), None, 15)?;
    emitter.checkpoint(
        "desktop_all_tools_nobg",
        serde_json::json!({ "panels": panels_stats(&panels), "windows": win_stats(&windows, &desktop_gpu) }),
    );

    // Checkpoint 5: All tools with default Background::PatternWaves
    {
        let mut s2 = (*snap).clone();
        s2.settings.appearance = AppearanceSettings::default();
        snap = Arc::new(s2);
        ground::follow_settings(&snap.settings);
    }
    // The picture comes as in the app (a helper, off the loop): turns until it is there.
    let asked = Instant::now();
    while ground::held_bytes() == 0 && asked.elapsed() < Duration::from_secs(30) {
        step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, Some(Around::QuickMenu), None, 5)?;
    }
    step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, Some(Around::QuickMenu), None, 15)?;
    emitter.checkpoint(
        "desktop_all_tools_bg",
        serde_json::json!({ "panels": panels_stats(&panels), "windows": win_stats(&windows, &desktop_gpu) }),
    );

    // Checkpoint 6: Social
    panels.open_sheet(Sheet::Social, "Social", &snap);
    panels.social.scroll_on = panels::SocialList::People;
    panels.facts.social.scroll_on = panels::SocialList::People;
    step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, Some(Around::QuickMenu), None, 20)?;
    for _ in 0..8 {
        step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, Some(Around::QuickMenu), Some(-6.0), 4)?;
    }
    step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, Some(Around::QuickMenu), None, 12)?;
    emitter.checkpoint(
        "desktop_social",
        serde_json::json!({ "panels": panels_stats(&panels), "windows": win_stats(&windows, &desktop_gpu) }),
    );

    // Checkpoint 7: Pictures
    if c.evict_caches {
        evict_sheet_caches(&mut panels, false, 16, false);
    }
    panels.open_sheet(Sheet::Pictures, "Pictures", &snap);
    step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, Some(Around::QuickMenu), None, 25)?;
    for _ in 0..10 {
        step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, Some(Around::QuickMenu), Some(-5.0), 6)?;
    }
    step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, Some(Around::QuickMenu), None, 25)?;
    emitter.checkpoint(
        "desktop_pictures",
        serde_json::json!({ "panels": panels_stats(&panels), "windows": win_stats(&windows, &desktop_gpu) }),
    );

    // Checkpoint 8: Worlds (realistic 24 MB PICTURES_HOLD = 27 thumbnails)
    panels.act(Action::Worlds, &snap, &mut super::Pressed::default());
    if let Some(worlds) = panels.stage.worlds.as_mut() {
        let (entries, images) = world_entries_and_images(WORLDS_THUMBS_CAP);
        let _ = worlds.freeze_scroll_fixture(entries, images);
    }
    step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, Some(Around::QuickMenu), None, 20)?;
    emitter.checkpoint(
        "desktop_worlds",
        serde_json::json!({ "panels": panels_stats(&panels), "windows": win_stats(&windows, &desktop_gpu) }),
    );

    // Checkpoint 9: YouTube (VideoHistory + Menu)
    if c.evict_caches {
        evict_sheet_caches(&mut panels, false, 16, false);
    }
    seed_youtube_thumbs(&mut panels);
    panels.open_sheet(Sheet::VideoHistory, "Video history", &snap);
    step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, Some(Around::QuickMenu), None, 20)?;
    panels.open_sheet(Sheet::Menu, "YouTube", &snap);
    step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, Some(Around::QuickMenu), None, 15)?;
    emitter.checkpoint(
        "desktop_youtube",
        serde_json::json!({ "panels": panels_stats(&panels), "windows": win_stats(&windows, &desktop_gpu) }),
    );

    // Checkpoint 10: Wheel
    panels.close_sheet();
    if c.evict_caches {
        evict_sheet_caches(&mut panels, false, 16, true);
        panels.rested.clear();
        if let Some(gpu) = desktop_gpu.as_mut() {
            gpu.clear_all_textures();
        }
        panels.stage.canvas.mark_gpu_behind();
    }
    step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, Some(Around::Wheel), None, 15)?;
    emitter.checkpoint(
        "desktop_wheel",
        serde_json::json!({ "panels": panels_stats(&panels), "windows": win_stats(&windows, &desktop_gpu) }),
    );

    // Checkpoint 11: Closed rest
    step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, None, None, 10)?;
    if c.evict_caches {
        panels.rested.clear();
        windows.clear();
        evict_sheet_caches(&mut panels, false, 8, true);
        if let Some(gpu) = desktop_gpu.as_mut() {
            gpu.clear_all_textures();
        }
        panels.stage.canvas.mark_gpu_behind();
    } else {
        for w in windows.values_mut() {
            w.hide();
        }
        if let Some(gpu) = desktop_gpu.as_mut() {
            gpu.hide_and_clear();
        }
    }
    emitter.checkpoint(
        "desktop_closed_rest",
        serde_json::json!({ "panels": panels_stats(&panels), "windows": win_stats(&windows, &desktop_gpu) }),
    );

    // Checkpoint 12: Japanese
    orbiters_i18n::set_language(orbiters_i18n::Language::Ja);
    panels.open_sheet(Sheet::All, "All tools", &snap);
    step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, Some(Around::QuickMenu), None, 15)?;
    panels.open_sheet(Sheet::Social, "Social", &snap);
    step_desktop(&mut panels, &snap, &mut windows, &mut desktop_gpu, &looker_gpu, &mut hints, Some(Around::QuickMenu), None, 15)?;
    emitter.checkpoint(
        "desktop_ja_social",
        serde_json::json!({ "panels": panels_stats(&panels), "windows": win_stats(&windows, &desktop_gpu) }),
    );
    orbiters_i18n::set_language(orbiters_i18n::Language::En);

    drop(looker_gpu);
    Ok(())
}

// --------------------------------------------------------------------------------------------- Best look mode (`--mode best-look --rendering best|optimized`)

/// One turn of the desktop loop as `desktop::run` has it for the sheets (the GPU sheet and the panel windows, off-screen), paced as it is: one picture
/// a refresh (60 Hz) while something moves or a sheet was presented, else `TURN`. Says whether the sheet was presented.
struct DeskRig {
    panels: Panels,
    snap: Arc<Snapshot>,
    windows: HashMap<Zone, PanelWindow>,
    gpu: Option<DesktopGpuSheet>,
    hints: Hints,
    /// The work of the last turn, its wait not counted.
    last_work_ms: f64,
}

impl DeskRig {
    fn turn(&mut self, around: Option<Around>) -> anyhow::Result<bool> {
        let began = Instant::now();
        let (panels, snap, windows) = (&mut self.panels, &self.snap, &mut self.windows);
        desktop::pump();
        let places = match around {
            Some(a) => zones::layout_as(a, CLIENT_1080P, false),
            None => Vec::new(),
        };
        (panels.takeover_place, panels.back_place) = zones::sheet_places(CLIENT_1080P, snap.settings.orbit.page_size(true));
        panels.hint_place = zones::place(Zone::SheetHint, CLIENT_1080P);
        panels.set_open(around, places, snap);
        panels.follow_note(snap);
        panels.follow(snap, 0);
        panels.menu_turn(snap);
        panels.set_pointing(false, false);
        panels.set_key_caps(false);
        self.hints.follow(around, false);
        panels.set_hint(self.hints.now(around, false));
        panels.step_springs(1.0 / 60.0);
        let mut presented = false;
        if panels.takeover.is_none() {
            if let Some(gpu) = self.gpu.as_mut() {
                gpu.hide_and_clear();
            }
        } else {
            if self.gpu.is_none() {
                self.gpu = Some(DesktopGpuSheet::new().map_err(|e| anyhow::anyhow!("DesktopGpuSheet: {e}"))?);
            }
            let dgpu = self.gpu.as_mut().unwrap();
            let takeover_alpha = panels.takeover.as_ref().map_or(255, |p| desktop::placed_at(p, OFFSCREEN_ORIGIN).2);
            let takeover_px = panels.takeover.as_ref().map_or([1, 1], |p| p.px);
            let force = dgpu.window().is_none_or(|w| w.size() != takeover_px || !w.has_frame());
            panels
                .paint_desktop_gpu(
                    snap,
                    takeover_alpha,
                    force,
                    |panel, changed| {
                        let [w, h] = panel.px;
                        let win = windows.entry(panel.zone).and_modify(|existing| {
                            if existing.size() != [w, h] {
                                *existing = PanelWindow::new(w, h, false).expect("PanelWindow recreate");
                            }
                        });
                        let win = match win {
                            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                            std::collections::hash_map::Entry::Vacant(e) => e.insert(PanelWindow::new(w, h, false).expect("PanelWindow")),
                        };
                        win.picture(panel.pixels(), changed);
                    },
                    |canvas, frame, post| {
                        presented = true;
                        dgpu.render_and_present(canvas, frame, post, false)
                    },
                )
                .map_err(|e| anyhow::anyhow!("paint_desktop_gpu: {e}"))?;
        }
        if panels.takeover.is_none() {
            panels.paint(snap, |panel, changed| {
                let [w, h] = panel.px;
                let win = windows.entry(panel.zone).or_insert_with(|| PanelWindow::new(w, h, false).expect("PanelWindow"));
                if win.size() != [w, h] {
                    *win = PanelWindow::new(w, h, false).expect("PanelWindow recreate");
                }
                win.picture(panel.pixels(), changed);
            });
        }
        let showing: Vec<(Zone, POINT, u8)> = panels.all().filter(|p| p.painted && p.shown).map(|p| desktop::placed_at(p, OFFSCREEN_ORIGIN)).collect();
        for (zone, at, alpha) in &showing {
            if *zone == Zone::Takeover {
                if let Some(w) = self.gpu.as_mut().and_then(DesktopGpuSheet::window_mut) {
                    let _ = w.place(*at, *alpha);
                }
                continue;
            }
            if let Some(w) = windows.get_mut(zone) {
                w.place_if_changed(*at, *alpha);
            }
        }
        for (zone, w) in windows.iter_mut() {
            if *zone == Zone::Takeover || !showing.iter().any(|(z, _, _)| z == zone) {
                w.hide();
            }
        }
        self.last_work_ms = began.elapsed().as_secs_f64() * 1000.0;
        let wait = if presented || self.panels.animating() { Duration::from_secs_f64(1.0 / 60.0) } else { desktop::TURN };
        if let Some(rest) = wait.checked_sub(began.elapsed()) {
            std::thread::sleep(rest);
        }
        Ok(presented)
    }
}

/// The helper's memory now: (private working set, private bytes) in MB; None when it is not running.
fn helper_now() -> Option<(f64, f64)> {
    let pid = crate::ground_helper::STUDY_PID.load(std::sync::atomic::Ordering::Relaxed);
    if pid == 0 {
        return None;
    }
    crate::perf::scan().into_iter().find(|p| p.pid == pid).map(|p| (p.private_working as f64 / 1048576.0, p.private as f64 / 1048576.0))
}

/// Runs `secs` of turns with `around` open, and says what was seen: when the sheet was first presented, when it first showed the background (a picture
/// held, Optimized) and the opening's first frame (Best look), its frames presented and their spacing, and the presents after the opening was over.
fn best_phase(rig: &mut DeskRig, name: &str, around: Option<Around>, secs: f64, from: Instant) -> anyhow::Result<serde_json::Value> {
    let frames_from = ground::STUDY_FRAMES.load(std::sync::atomic::Ordering::Relaxed);
    let wait_from = ground::STUDY_WAIT_US.load(std::sync::atomic::Ordering::Relaxed);
    let work_from = ground::STUDY_WORK_US.load(std::sync::atomic::Ordering::Relaxed);
    let mut first_present: Option<f64> = None;
    let mut first_ground: Option<f64> = None;
    let mut first_frame: Option<f64> = None;
    let mut playing_presents: Vec<f64> = Vec::new();
    let mut ended: Option<f64> = None;
    let mut rest_presents = 0u32;
    let mut turns = 0u32;
    let mut helper_peak = (0.0f64, 0.0f64);
    let mut helper_seen_last: Option<f64> = None;
    let mut last_sample = Instant::now() - Duration::from_secs(1);
    let mut was_playing = false;
    let mut first_turn_ms: Option<f64> = None;
    let mut work: Vec<f64> = Vec::new();
    while from.elapsed().as_secs_f64() < secs {
        let turn_began = Instant::now();
        let presented = rig.turn(around)?;
        first_turn_ms.get_or_insert(turn_began.elapsed().as_secs_f64() * 1000.0);
        if presented {
            work.push(rig.last_work_ms);
        }
        turns += 1;
        let t = from.elapsed().as_secs_f64() * 1000.0;
        let playing = ground::playing();
        let frames = ground::STUDY_FRAMES.load(std::sync::atomic::Ordering::Relaxed) - frames_from;
        if presented {
            first_present.get_or_insert(t);
            if ground::held_bytes() > 0 {
                first_ground.get_or_insert(t);
            }
            if frames > 0 && first_frame.is_none() {
                first_frame = Some(t);
            }
            if frames > 0 && (playing || ended.is_none()) {
                playing_presents.push(t);
            } else if ended.is_some() {
                rest_presents += 1;
            }
        }
        if was_playing && !playing && ended.is_none() {
            ended = Some(t);
        }
        was_playing = playing;
        if last_sample.elapsed() >= Duration::from_millis(100) {
            last_sample = Instant::now();
            if let Some((pw, pr)) = helper_now() {
                helper_peak = (helper_peak.0.max(pw), helper_peak.1.max(pr));
                helper_seen_last = Some(t);
            }
        }
    }
    let gaps: Vec<f64> = playing_presents.windows(2).map(|w| w[1] - w[0]).collect();
    let mut sorted = gaps.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pct = |q: f64| sorted.get(((sorted.len() as f64 - 1.0) * q).round() as usize).copied();
    let span = match (playing_presents.first(), playing_presents.last()) {
        (Some(a), Some(b)) if b > a => (b - a) / 1000.0,
        _ => 0.0,
    };
    let made = (ground::STUDY_FRAMES.load(std::sync::atomic::Ordering::Relaxed) - frames_from).max(1) as f64;
    let player_wait = (ground::STUDY_WAIT_US.load(std::sync::atomic::Ordering::Relaxed) - wait_from) as f64 / 1000.0 / made;
    let player_work = (ground::STUDY_WORK_US.load(std::sync::atomic::Ordering::Relaxed) - work_from) as f64 / 1000.0 / made;
    Ok(serde_json::json!({
        "phase": name,
        "turns": turns,
        "first_turn_ms": first_turn_ms,
        "present_work_mean_ms": if work.is_empty() { 0.0 } else { work.iter().sum::<f64>() / work.len() as f64 },
        "private_working_mb": crate::perf::own::now().private_working,
        "rested_parts": rig.panels.rested.len(),
        "first_present_ms": first_present,
        "first_ground_ms": first_ground,
        "first_opening_frame_ms": first_frame,
        "opening_ended_ms": ended,
        "opening_frames_made": ground::STUDY_FRAMES.load(std::sync::atomic::Ordering::Relaxed) - frames_from,
        "opening_presents": playing_presents.len(),
        "player_wait_ms_per_frame": player_wait,
        "player_work_ms_per_frame": player_work,
        "opening_fps": if span > 0.0 { (playing_presents.len() as f64 - 1.0) / span } else { 0.0 },
        "gap_p50_ms": pct(0.5),
        "gap_p90_ms": pct(0.9),
        "gap_max_ms": sorted.last(),
        "presents_at_rest": rest_presents,
        "helper_peak_private_working_mb": helper_peak.0,
        "helper_peak_private_mb": helper_peak.1,
        "helper_seen_last_ms": helper_seen_last,
        "helper_alive_at_end": helper_now().is_some(),
    }))
}

/// The Quick Menu opened for `qm_for` seconds (as a person opens it, then presses a page), then `sheet`.
fn open_page(rig: &mut DeskRig, sheet: Sheet, title: &str, qm_for: f64) -> anyhow::Result<()> {
    let from = Instant::now();
    loop {
        rig.turn(Some(Around::QuickMenu))?;
        if from.elapsed().as_secs_f64() >= qm_for {
            break;
        }
    }
    let snap = rig.snap.clone();
    rig.panels.open_sheet(sheet, title, &snap);
    Ok(())
}

fn run_best_look(emitter: &mut Emitter, idle: Idle, backend: crate::backend::Ctl, best: bool) -> anyhow::Result<()> {
    if !crate::overlay::ram_before() {
        crate::worlds::keep_by_default(crate::overlay::PICTURES_HOLD);
    }
    desktop::init_dpi_and_winrt();
    let scratch = orbiters_core::paths::cache_dir().join("ram-study-desktop");
    let mut settings = Settings { sessions_dir: scratch.join("sessions"), picture_folders: Vec::new(), ..Settings::default() };
    settings.appearance = AppearanceSettings::default();
    let opt = std::env::var("ORBITERS_STUDY_OPTIMIZED").is_ok_and(|v| v == "1");
    settings.orbit.rendering = if best {
        orbiters_core::settings::MenuRendering::BestLook
    } else if opt {
        orbiters_core::settings::MenuRendering::Optimized
    } else {
        orbiters_core::settings::MenuRendering::Normal
    };
    let snap = Arc::new(idle(&settings, &[]));
    ground::follow_settings(&snap.settings);
    let mut panels = desktop::desktop_panels(backend);
    panels.recents.lister = Some(study_recents_list);
    let mut rig = DeskRig { panels, snap, windows: HashMap::new(), gpu: None, hints: Hints::default(), last_work_ms: 0.0 };
    let mut phases = Vec::new();
    // The app has been running a while, the menu closed.
    let from = Instant::now();
    best_phase(&mut rig, "idle", None, 3.0, from)?;
    emitter.checkpoint("best_idle", serde_json::json!({ "best": best, "helper": helper_now() }));
    // 1. The first opening after a start: All tools from the Quick Menu.
    let snap = rig.snap.clone();
    open_page(&mut rig, Sheet::All, "All tools", 0.5)?;
    phases.push(best_phase(&mut rig, "first_open", Some(Around::QuickMenu), 8.0, Instant::now())?);
    emitter.checkpoint("best_first_open", serde_json::json!({ "best": best, "phase": phases.last() }));
    // 2. At rest with the page open: nothing should be presented.
    phases.push(best_phase(&mut rig, "open_at_rest", Some(Around::QuickMenu), 4.0, Instant::now())?);
    // 3. Another page.
    rig.panels.open_sheet(Sheet::Settings, "Settings", &snap);
    phases.push(best_phase(&mut rig, "page_change", Some(Around::QuickMenu), 8.0, Instant::now())?);
    // 4. Closed a moment, opened again.
    rig.panels.close_sheet();
    phases.push(best_phase(&mut rig, "closed_short", None, 2.0, Instant::now())?);
    open_page(&mut rig, Sheet::All, "All tools", 0.5)?;
    phases.push(best_phase(&mut rig, "reopen_warm", Some(Around::QuickMenu), 8.0, Instant::now())?);
    // 5. Closed long (past the helper's linger), opened again.
    rig.panels.close_sheet();
    phases.push(best_phase(&mut rig, "closed_long", None, 30.0, Instant::now())?);
    emitter.checkpoint("best_closed_long", serde_json::json!({ "best": best, "helper": helper_now() }));
    open_page(&mut rig, Sheet::All, "All tools", 0.5)?;
    phases.push(best_phase(&mut rig, "reopen_cold", Some(Around::QuickMenu), 8.0, Instant::now())?);
    rig.panels.close_sheet();
    phases.push(best_phase(&mut rig, "closed_long2", None, 30.0, Instant::now())?);
    open_page(&mut rig, Sheet::All, "All tools", 0.0)?;
    phases.push(best_phase(&mut rig, "reopen_cold_at_once", Some(Around::QuickMenu), 8.0, Instant::now())?);
    rig.panels.close_sheet();
    phases.push(best_phase(&mut rig, "closed_end", None, 30.0, Instant::now())?);
    emitter.checkpoint("best_done", serde_json::json!({ "best": best, "phases": phases, "helper": helper_now() }));
    Ok(())
}


/// `--mode best-steady`: All tools opened from the Quick Menu and left open (the owner, 2026-12-13: Best look's background keeps moving while a
/// menu is up). After its opening, `ORBITERS_STUDY_STEADY_S` seconds (30) of turns, read each second: this process's and the helper's CPU (percent
/// of one core), their GPU (the busiest engine they use, percent), their private working sets, and the sheet's presents. Then closed, and how long the
/// helper lives after.
fn run_best_steady(emitter: &mut Emitter, idle: Idle, backend: crate::backend::Ctl, best: bool) -> anyhow::Result<()> {
    if !crate::overlay::ram_before() {
        crate::worlds::keep_by_default(crate::overlay::PICTURES_HOLD);
    }
    desktop::init_dpi_and_winrt();
    let scratch = orbiters_core::paths::cache_dir().join("ram-study-desktop");
    let mut settings = Settings { sessions_dir: scratch.join("sessions"), picture_folders: Vec::new(), ..Settings::default() };
    settings.appearance = AppearanceSettings::default();
    let opt = std::env::var("ORBITERS_STUDY_OPTIMIZED").is_ok_and(|v| v == "1");
    settings.orbit.rendering = if best {
        orbiters_core::settings::MenuRendering::BestLook
    } else if opt {
        orbiters_core::settings::MenuRendering::Optimized
    } else {
        orbiters_core::settings::MenuRendering::Normal
    };
    let snap = Arc::new(idle(&settings, &[]));
    ground::follow_settings(&snap.settings);
    let mut panels = desktop::desktop_panels(backend);
    panels.recents.lister = Some(study_recents_list);
    let mut rig = DeskRig { panels, snap, windows: HashMap::new(), gpu: None, hints: Hints::default(), last_work_ms: 0.0 };
    best_phase(&mut rig, "idle", None, 3.0, Instant::now())?;
    open_page(&mut rig, Sheet::All, "All tools", 0.5)?;
    let opening = best_phase(&mut rig, "opening", Some(Around::QuickMenu), 8.0, Instant::now())?;
    let steady_for = std::env::var("ORBITERS_STUDY_STEADY_S").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(30.0);
    let own = std::process::id();
    let mut gpu = crate::perf::gpu::Gpu::open();
    if let Some(g) = gpu.as_mut() {
        let _ = g.sample();
    }
    let cpu_of = |pid: u32| crate::perf::scan().into_iter().find(|p| p.pid == pid).map(|p| (p.cpu, p.private_working as f64 / 1048576.0));
    let mut seconds = Vec::new();
    let from = Instant::now();
    let mut mark = (Instant::now(), cpu_of(own).map_or(0, |c| c.0), crate::ground_helper::STUDY_PID.load(std::sync::atomic::Ordering::Relaxed), 0u64);
    mark.3 = cpu_of(mark.2).map_or(0, |c| c.0);
    let mut presents = 0u32;
    let mut frames_from = ground::STUDY_FRAMES.load(std::sync::atomic::Ordering::Relaxed);
    let mut work = Vec::new();
    while from.elapsed().as_secs_f64() < steady_for {
        if rig.turn(Some(Around::QuickMenu))? {
            presents += 1;
            work.push(rig.last_work_ms);
        }
        if mark.0.elapsed() >= Duration::from_secs(1) {
            let wall = mark.0.elapsed().as_secs_f64();
            let helper = crate::ground_helper::STUDY_PID.load(std::sync::atomic::Ordering::Relaxed);
            let (own_cpu, own_mb) = cpu_of(own).unwrap_or((mark.1, 0.0));
            let (helper_cpu, helper_mb) = if helper == mark.2 { cpu_of(helper).unwrap_or((mark.3, 0.0)) } else { (mark.3, 0.0) };
            let gpu_now = gpu.as_mut().and_then(|g| g.sample());
            let frames = ground::STUDY_FRAMES.load(std::sync::atomic::Ordering::Relaxed);
            seconds.push(serde_json::json!({
                "own_cpu_pct_of_core": (own_cpu.saturating_sub(mark.1)) as f64 / 1e7 / wall * 100.0,
                "helper_cpu_pct_of_core": (helper_cpu.saturating_sub(mark.3)) as f64 / 1e7 / wall * 100.0,
                "own_gpu_pct": gpu_now.as_ref().map(|g| g.of(&[own]).0),
                "helper_gpu_pct": gpu_now.as_ref().map(|g| g.of(&[helper]).0),
                "own_private_working_mb": own_mb,
                "helper_private_working_mb": helper_mb,
                "helper_alive": helper != 0 && cpu_of(helper).is_some(),
                "presents_per_s": presents as f64 / wall,
                "frames_per_s": (frames - frames_from) as f64 / wall,
                "present_work_mean_ms": if work.is_empty() { 0.0 } else { work.iter().sum::<f64>() / work.len() as f64 },
            }));
            mark = (Instant::now(), own_cpu, helper, helper_cpu);
            presents = 0;
            frames_from = frames;
            work.clear();
        }
    }
    rig.panels.close_sheet();
    let closed = best_phase(&mut rig, "closed", None, 10.0, Instant::now())?;
    emitter.checkpoint("steady_done", serde_json::json!({ "best": best, "opening": opening, "steady": seconds, "closed": closed, "helper": helper_now() }));
    Ok(())
}

/// `--mode keep-times`: the parts kept after a close ([`super::rests_for`], `ORBITERS_STUDY_RESTS_FOR_S`), Optimized: the menu and a page closed, then opened
/// again after 5 s and after 75 s; the memory while closed and the time to open again.
fn run_keep_times(emitter: &mut Emitter, idle: Idle, backend: crate::backend::Ctl) -> anyhow::Result<()> {
    if !crate::overlay::ram_before() {
        crate::worlds::keep_by_default(crate::overlay::PICTURES_HOLD);
    }
    desktop::init_dpi_and_winrt();
    let scratch = orbiters_core::paths::cache_dir().join("ram-study-desktop");
    let mut settings = Settings { sessions_dir: scratch.join("sessions"), picture_folders: Vec::new(), ..Settings::default() };
    settings.appearance = AppearanceSettings::default();
    let snap = Arc::new(idle(&settings, &[]));
    ground::follow_settings(&snap.settings);
    let mut panels = desktop::desktop_panels(backend);
    panels.recents.lister = Some(study_recents_list);
    panels.faces = Some(make_synth_faces());
    let mut rig = DeskRig { panels, snap: snap.clone(), windows: HashMap::new(), gpu: None, hints: Hints::default(), last_work_ms: 0.0 };
    let mut phases = Vec::new();
    best_phase(&mut rig, "idle", None, 2.0, Instant::now())?;
    // The first opening: the Quick Menu, All tools, Social, back to All tools (its picture made meanwhile).
    open_page(&mut rig, Sheet::All, "All tools", 0.5)?;
    phases.push(best_phase(&mut rig, "first_open", Some(Around::QuickMenu), 4.0, Instant::now())?);
    rig.panels.open_sheet(Sheet::Social, "Social", &snap);
    best_phase(&mut rig, "social", Some(Around::QuickMenu), 2.0, Instant::now())?;
    rig.panels.open_sheet(Sheet::All, "All tools", &snap);
    best_phase(&mut rig, "all_again", Some(Around::QuickMenu), 2.0, Instant::now())?;
    for (closed_for, name) in [(5.0, "after_5s"), (75.0, "after_75s")] {
        rig.panels.close_sheet();
        phases.push(best_phase(&mut rig, &format!("closed_{name}"), None, closed_for, Instant::now())?);
        emitter.checkpoint(&format!("keep_closed_{name}"), serde_json::json!({ "rested": rig.panels.rested.len() }));
        // The Quick Menu's parts: kept, or made again.
        phases.push(best_phase(&mut rig, &format!("reopen_qm_{name}"), Some(Around::QuickMenu), 0.5, Instant::now())?);
        rig.panels.open_sheet(Sheet::All, "All tools", &snap);
        phases.push(best_phase(&mut rig, &format!("reopen_page_{name}"), Some(Around::QuickMenu), 3.0, Instant::now())?);
        emitter.checkpoint(&format!("keep_reopen_{name}"), serde_json::json!({ "rested": rig.panels.rested.len() }));
    }
    emitter.checkpoint("keep_done", serde_json::json!({ "rests_for_s": super::rests_for().as_secs_f64(), "phases": phases }));
    Ok(())
}

// --------------------------------------------------------------------------------------------- VR mode

struct VrBootExtras {
    tab_ctx: Option<egui::Context>,
    tab_sw: Option<orbiters_ui::software::Software>,
    legacy_menu_canvas: Option<Canvas>,
    legacy_menu_host: Option<crate::menu_host::MenuHost>,
    legacy_menu_worlds: Option<crate::overlay::worlds::Worlds>,
    coverage_canvas: Option<Canvas>,
    watch_canvas: Option<Canvas>,
    strip_canvas: Option<Canvas>,
    prompt_canvas: Option<Canvas>,
}

impl VrBootExtras {
    fn new(lazy: bool) -> Self {
        if lazy {
            // Shipped Wave 1B: Dashboard Tab, legacy MenuOverlay, Coverage, Watch, Strip, Prompt are all lazy on first show.
            return Self {
                tab_ctx: None,
                tab_sw: None,
                legacy_menu_canvas: None,
                legacy_menu_host: None,
                legacy_menu_worlds: None,
                coverage_canvas: None,
                watch_canvas: None,
                strip_canvas: None,
                prompt_canvas: None,
            };
        }
        let tab_ctx = egui::Context::default();
        orbiters_ui::install(&tab_ctx);
        let tab_sw = orbiters_ui::software::Software::new(crate::overlay::tab::PX[0], crate::overlay::tab::PX[1]);
        let legacy_menu_canvas = Canvas::new(
            orbiters_n4n0_core::menu::layout::WIDTH as u32,
            orbiters_n4n0_core::menu::layout::HEIGHT as u32,
        );
        let legacy_menu_host = crate::menu_host::MenuHost::new(legacy_menu_canvas.ctx().clone());
        let legacy_menu_worlds = crate::overlay::worlds::Worlds::alone(legacy_menu_canvas.ctx().clone());
        let coverage_canvas = Canvas::new(crate::overlay::coverage::PX[0], crate::overlay::coverage::PX[1]);
        let watch_canvas = Canvas::new(crate::overlay::floating::watch::PX, crate::overlay::floating::watch::PX);
        let strip_canvas = Canvas::new(crate::overlay::floating::strip::PX[0], crate::overlay::floating::strip::PX[1]);
        let prompt_canvas = Canvas::new(crate::wake_offer::VR_PX[0], crate::wake_offer::VR_PX[1]);
        Self {
            tab_ctx: Some(tab_ctx),
            tab_sw: Some(tab_sw),
            legacy_menu_canvas: Some(legacy_menu_canvas),
            legacy_menu_host: Some(legacy_menu_host),
            legacy_menu_worlds: Some(legacy_menu_worlds),
            coverage_canvas: Some(coverage_canvas),
            watch_canvas: Some(watch_canvas),
            strip_canvas: Some(strip_canvas),
            prompt_canvas: Some(prompt_canvas),
        }
    }

    fn ensure_tab(&mut self) -> (&egui::Context, &mut orbiters_ui::software::Software) {
        let ctx = self.tab_ctx.get_or_insert_with(|| {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            ctx
        });
        let sw = self
            .tab_sw
            .get_or_insert_with(|| orbiters_ui::software::Software::new(crate::overlay::tab::PX[0], crate::overlay::tab::PX[1]));
        (ctx, sw)
    }

    fn stats(&self) -> serde_json::Value {
        let canvases = [
            self.legacy_menu_canvas.as_ref(),
            self.coverage_canvas.as_ref(),
            self.watch_canvas.as_ref(),
            self.strip_canvas.as_ref(),
            self.prompt_canvas.as_ref(),
        ];
        let mut px = self.tab_sw.as_ref().map_or(0, |s| s.pixels().len());
        let mut atlas = 0usize;
        let mut tex = 0usize;
        for c in canvases.into_iter().flatten() {
            let (p, t, _) = c.ram_sw_stats();
            px += p;
            tex += t;
            atlas += c.atlas_bytes();
        }
        serde_json::json!({
            "tab_sw_pixels_bytes": self.tab_sw.as_ref().map_or(0, |s| s.pixels().len()),
            "extras_total_sw_pixels_bytes": px,
            "extras_total_atlas_bytes": atlas,
            "extras_total_sw_textures_bytes": tex,
            "has_legacy_menu": self.legacy_menu_host.is_some() && self.legacy_menu_worlds.is_some(),
        })
    }
}

fn run_vr(emitter: &mut Emitter, software_only: bool, idle: Idle, backend: crate::backend::Ctl) -> anyhow::Result<()> {
    let c = cuts();
    crate::worlds::keep_by_default(crate::overlay::PICTURES_HOLD);

    let scratch = orbiters_core::paths::cache_dir().join("ram-study-vr");
    let pics = ensure_pictures(&scratch.join("pictures"))?;
    let _ = STUDY_PICTURES.set(pics);

    let mut settings = Settings { sessions_dir: scratch.join("sessions"), picture_folders: Vec::new(), ..Settings::default() };
    settings.appearance = AppearanceSettings { background: Background::None, ..AppearanceSettings::default() };
    let mut snap_val = idle(&settings, &[]);
    snap_val.steamvr.running = true;
    snap_val.steamvr.overlay = true;
    populate_friends(&mut snap_val);
    let mut snap = Arc::new(snap_val);
    ground::follow_settings(&snap.settings);

    emitter.checkpoint("vr_bare", serde_json::json!({ "software_only": software_only, "cuts": format!("{c:?}") }));

    let shipped_evict = !crate::overlay::ram_before();
    let mut extras = VrBootExtras::new(shipped_evict || c.evict_caches);
    emitter.checkpoint("vr_boot_extras", serde_json::json!({ "extras": extras.stats() }));

    let mut panels = Panels::new(backend.clone(), 2.0, true).with_page_worker();
    panels.recents.lister = Some(study_recents_list);
    panels.faces = Some(make_synth_faces());
    panels.history.stand_in(panels::history_sheet::sample(HISTORY_COUNT, 1_800_000_000));

    let mut gpu = orbiters_openvr::gpu::OverlayTextures::new(None).map_err(|e| anyhow::anyhow!("OverlayTextures: {e}"))?;
    let mut vr_sheet = if software_only {
        None
    } else {
        Some(GpuSheetRenderer::new(gpu.device().clone(), gpu.context().clone()).map_err(|e| anyhow::anyhow!("GpuSheetRenderer: {e}"))?)
    };
    let mut handles: HashMap<Zone, (orbiters_openvr::OverlayHandle, [u32; 2])> = HashMap::new();

    let vr_gpu_stats = |handles: &HashMap<Zone, (orbiters_openvr::OverlayHandle, [u32; 2])>, vr_sheet: &Option<GpuSheetRenderer>| {
        let ov_tex_bytes: usize = handles.values().map(|(_, [w, h])| (*w as usize) * (*h as usize) * 4 * 2).sum();
        serde_json::json!({
            "overlay_handles": handles.len(),
            "overlay_textures_est_bytes": ov_tex_bytes,
            "gpu_sheet": vr_sheet.as_ref().map(GpuSheetRenderer::ram_stats),
        })
    };

    emitter.checkpoint(
        "vr_idle",
        serde_json::json!({ "panels": panels_stats(&panels), "vr_gpu": vr_gpu_stats(&handles, &vr_sheet), "extras": extras.stats() }),
    );

    let step_vr = |panels: &mut Panels,
                   snap: &Arc<Snapshot>,
                   gpu: &mut orbiters_openvr::gpu::OverlayTextures,
                   vr_sheet: &mut Option<GpuSheetRenderer>,
                   handles: &mut HashMap<Zone, (orbiters_openvr::OverlayHandle, [u32; 2])>,
                   around: Option<Around>,
                   stick: Option<f32>,
                   turns: usize|
     -> anyhow::Result<()> {
        for _ in 0..turns {
            let mut places = match around {
                Some(Around::QuickMenu) => vr::quick_menu_places(0),
                Some(Around::Wheel) => Zone::around(Around::Wheel).iter().map(|z| vr::wheel_place(*z)).collect(),
                Some(Around::Camera) => vr::camera_places(true, orbiters_core::settings::CameraToolsOn::default()),
                None => Vec::new(),
            };
            panels.way_back(around, &mut places);
            panels.takeover_place = Some(vr::sheet_place(Zone::Takeover));
            panels.back_place = Some(vr::sheet_place(Zone::SheetBack));
            panels.view_taken = false;
            panels.set_open(around, places, snap);
            panels.follow(snap, 0);
            panels.menu_turn(snap);
            if let Some(up) = stick {
                panels.stick(up, 0.05, snap);
            }
            panels.step_springs(0.05);
            let _ = panels.world_relay(crate::overlay::worlds::panel::Status { headset: true, ..Default::default() });

            let page_top = panels
                .all()
                .find(|p| p.zone == Zone::SheetBack)
                .zip(panels.takeover.as_ref())
                .and_then(|(b, p)| vr::page_row(b, p));

            if let (Some(top), Some(sheet_gpu)) = (page_top, vr_sheet.as_mut()) {
                let updated = panels
                    .paint_vr_gpu(
                        snap,
                        top,
                        |panel, changed| {
                            if matches!(panel.zone, Zone::SheetBack | Zone::Takeover) {
                                return;
                            }
                            let next = handles.len() as orbiters_openvr::OverlayHandle + 1;
                            let entry = handles.entry(panel.zone).or_insert((next, panel.px));
                            entry.1 = panel.px;
                            let _ = gpu.write_part(entry.0, panel.pixels(), panel.px[0], panel.px[1], changed);
                        },
                        sheet_gpu,
                    )
                    .map_err(|e| anyhow::anyhow!("paint_vr_gpu: {e}"))?;
                if let Some((compose_top, back_px)) = updated {
                    let next = handles.len() as orbiters_openvr::OverlayHandle + 1;
                    let entry = handles.entry(Zone::SheetBack).or_insert((next, back_px));
                    entry.1 = back_px;
                    let _ = gpu.render_target(entry.0, back_px[0], back_px[1], |_, _, dst| sheet_gpu.compose_vr_sheet(dst, compose_top));
                }
            } else {
                panels.paint(snap, |panel, changed| {
                    let next = handles.len() as orbiters_openvr::OverlayHandle + 1;
                    let entry = handles.entry(panel.zone).or_insert((next, panel.px));
                    entry.1 = panel.px;
                    let _ = gpu.write_part(entry.0, panel.pixels(), panel.px[0], panel.px[1], changed);
                });
            }
            if c.shared_panel_ctx && c.evict_caches {
                release_small_panel_sw_textures(panels);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    };

    step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, Some(Around::QuickMenu), None, 20)?;
    emitter.checkpoint(
        "vr_quick_menu",
        serde_json::json!({ "panels": panels_stats(&panels), "vr_gpu": vr_gpu_stats(&handles, &vr_sheet) }),
    );

    panels.open_sheet(Sheet::All, "All tools", &snap);
    step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, Some(Around::QuickMenu), None, 15)?;
    emitter.checkpoint(
        "vr_all_tools_nobg",
        serde_json::json!({ "panels": panels_stats(&panels), "vr_gpu": vr_gpu_stats(&handles, &vr_sheet) }),
    );

    {
        let mut s2 = (*snap).clone();
        s2.settings.appearance = AppearanceSettings::default();
        snap = Arc::new(s2);
        ground::follow_settings(&snap.settings);
    }
    let asked = Instant::now();
    while ground::held_bytes() == 0 && asked.elapsed() < Duration::from_secs(30) {
        step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, Some(Around::QuickMenu), None, 5)?;
    }
    step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, Some(Around::QuickMenu), None, 15)?;
    emitter.checkpoint(
        "vr_all_tools_bg",
        serde_json::json!({ "panels": panels_stats(&panels), "vr_gpu": vr_gpu_stats(&handles, &vr_sheet) }),
    );

    panels.open_sheet(Sheet::Social, "Social", &snap);
    panels.social.scroll_on = panels::SocialList::People;
    panels.facts.social.scroll_on = panels::SocialList::People;
    step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, Some(Around::QuickMenu), None, 20)?;
    for _ in 0..8 {
        step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, Some(Around::QuickMenu), Some(-0.9), 4)?;
    }
    step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, Some(Around::QuickMenu), None, 12)?;
    emitter.checkpoint(
        "vr_social",
        serde_json::json!({ "panels": panels_stats(&panels), "vr_gpu": vr_gpu_stats(&handles, &vr_sheet) }),
    );

    if c.evict_caches {
        evict_sheet_caches(&mut panels, false, 16, false);
    }
    panels.open_sheet(Sheet::Pictures, "Pictures", &snap);
    step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, Some(Around::QuickMenu), None, 25)?;
    for _ in 0..10 {
        step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, Some(Around::QuickMenu), Some(-0.9), 6)?;
    }
    step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, Some(Around::QuickMenu), None, 25)?;
    emitter.checkpoint(
        "vr_pictures",
        serde_json::json!({ "panels": panels_stats(&panels), "vr_gpu": vr_gpu_stats(&handles, &vr_sheet) }),
    );

    panels.act(Action::Worlds, &snap, &mut super::Pressed::default());
    if let Some(worlds) = panels.stage.worlds.as_mut() {
        let (entries, images) = world_entries_and_images(WORLDS_THUMBS_CAP);
        let _ = worlds.freeze_scroll_fixture(entries, images);
    }
    step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, Some(Around::QuickMenu), None, 20)?;
    emitter.checkpoint(
        "vr_worlds",
        serde_json::json!({ "panels": panels_stats(&panels), "vr_gpu": vr_gpu_stats(&handles, &vr_sheet) }),
    );

    if c.evict_caches {
        evict_sheet_caches(&mut panels, false, 16, false);
    }
    seed_youtube_thumbs(&mut panels);
    panels.open_sheet(Sheet::VideoHistory, "Video history", &snap);
    step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, Some(Around::QuickMenu), None, 20)?;
    panels.open_sheet(Sheet::Menu, "YouTube", &snap);
    step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, Some(Around::QuickMenu), None, 15)?;
    emitter.checkpoint(
        "vr_youtube",
        serde_json::json!({ "panels": panels_stats(&panels), "vr_gpu": vr_gpu_stats(&handles, &vr_sheet) }),
    );

    panels.close_sheet();
    if c.evict_caches {
        evict_sheet_caches(&mut panels, false, 16, true);
        panels.rested.clear();
        if let Some(sheet) = vr_sheet.as_mut() {
            sheet.clear_all_textures();
        }
        panels.stage.canvas.mark_gpu_behind();
    }
    step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, Some(Around::Wheel), None, 15)?;
    emitter.checkpoint(
        "vr_wheel",
        serde_json::json!({ "panels": panels_stats(&panels), "vr_gpu": vr_gpu_stats(&handles, &vr_sheet) }),
    );

    step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, None, None, 10)?;
    if shipped_evict || c.evict_caches {
        panels.evict_idle_caches(false);
        for (_, (h, _)) in handles.drain() {
            gpu.forget(h);
        }
        if let Some(sheet) = vr_sheet.as_mut() {
            sheet.clear_all_textures();
        }
        panels.stage.canvas.mark_gpu_behind();
        gpu.trim();
    } else if let Some(sheet) = vr_sheet.as_mut() {
        sheet.clear_caches();
    }
    emitter.checkpoint(
        "vr_closed_rest",
        serde_json::json!({ "panels": panels_stats(&panels), "vr_gpu": vr_gpu_stats(&handles, &vr_sheet) }),
    );

    let mut tab = crate::overlay::tab::Tab::default();
    {
        let (tab_ctx, tab_sw) = extras.ensure_tab();
        for i in 0..3 {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(pos2(0.0, 0.0), crate::overlay::tab::SIZE)),
                time: Some(i as f64 * 0.1),
                ..Default::default()
            };
            input.viewports.insert(
                egui::ViewportId::ROOT,
                egui::ViewportInfo { native_pixels_per_point: Some(crate::overlay::tab::PPP), ..Default::default() },
            );
            let mut full = tab_ctx.run_ui(input, |ui| {
                let _ = tab.show(ui, &snap, &backend);
            });
            tab_sw.set_textures(&mut full.textures_delta);
            let prims = tab_ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
            tab_sw.paint(&prims, full.pixels_per_point, Color32::TRANSPARENT);
            tab_sw.free_textures(&mut full.textures_delta);
        }
    }
    if c.evict_caches {
        // Dashboard closed: release Tab Software buffer!
        extras.tab_sw = None;
    }
    emitter.checkpoint(
        "vr_tab_painted",
        serde_json::json!({ "panels": panels_stats(&panels), "vr_gpu": vr_gpu_stats(&handles, &vr_sheet), "extras": extras.stats() }),
    );

    orbiters_i18n::set_language(orbiters_i18n::Language::Ja);
    panels.open_sheet(Sheet::All, "All tools", &snap);
    step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, Some(Around::QuickMenu), None, 15)?;
    panels.open_sheet(Sheet::Social, "Social", &snap);
    step_vr(&mut panels, &snap, &mut gpu, &mut vr_sheet, &mut handles, Some(Around::QuickMenu), None, 15)?;
    emitter.checkpoint(
        "vr_ja_social",
        serde_json::json!({ "panels": panels_stats(&panels), "vr_gpu": vr_gpu_stats(&handles, &vr_sheet) }),
    );
    orbiters_i18n::set_language(orbiters_i18n::Language::En);

    Ok(())
}

// --------------------------------------------------------------------------------------------- A menu opened again

/// A texture's pixels, as they lie (four bytes each).
fn pixels_of(dev: &ID3D11Device, ctx: &ID3D11DeviceContext, tex: &ID3D11Texture2D) -> anyhow::Result<Vec<u8>> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: a staging copy of a live texture of this device, mapped and read on this thread.
    unsafe {
        tex.GetDesc(&mut desc);
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        desc.MiscFlags = 0;
        let mut staging = None;
        dev.CreateTexture2D(&desc, None, Some(&mut staging))?;
        let staging: ID3D11Texture2D = staging.context("no staging texture")?;
        ctx.CopyResource(&staging, tex);
        let mut mapped = Default::default();
        ctx.Map(&staging, 0, windows::Win32::Graphics::Direct3D11::D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let mut out = Vec::with_capacity((desc.Width * desc.Height * 4) as usize);
        for y in 0..desc.Height as usize {
            out.extend_from_slice(std::slice::from_raw_parts((mapped.pData as *const u8).add(y * mapped.RowPitch as usize), desc.Width as usize * 4));
        }
        ctx.Unmap(&staging, 0);
        Ok(out)
    }
}

/// The sheet as a picture beside the study, over black: `--shots <dir>`.
fn sheet_shot(name: &str, tex: Option<&ID3D11Texture2D>, pixels: &[u8]) -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let (Some(dir), Some(tex)) = (args.iter().position(|a| a == "--shots").and_then(|i| args.get(i + 1)), tex) else { return Ok(()) };
    std::fs::create_dir_all(dir)?;
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: a plain query of a live texture.
    unsafe { tex.GetDesc(&mut desc) };
    let bgra = desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM;
    let rgba: Vec<u8> = pixels.chunks_exact(4).flat_map(|p| if bgra { [p[2], p[1], p[0], 255] } else { [p[0], p[1], p[2], 255] }).collect();
    crate::overlay::worlds::shots::write_png(&Path::new(dir).join(format!("{name}.png")), desc.Width, desc.Height, &rgba)
}

/// The share of pixels that differ to the eye.
fn differ(a: &[u8], b: &[u8]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 1.0;
    }
    let n = a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(x, y)| x.iter().zip(*y).any(|(p, q)| p.abs_diff(*q) > 24)).count();
    n as f64 / (a.len() / 4) as f64
}

/// `--mode vr-reopen` (batch 1233): each page of the headset's menu opened, closed, rested as `vr::maybe_evict_idle` does after 30 s and after
/// 10 min, with the graphics device kept or made again, then opened again: how many turns and milliseconds of the loop's own work until the
/// page is as it was before (every visible picture there; pixels compared, reading them back not counted).
fn run_vr_reopen(emitter: &mut Emitter, idle: Idle, backend: crate::backend::Ctl) -> anyhow::Result<()> {
    crate::worlds::keep_by_default(crate::overlay::PICTURES_HOLD);
    let scratch = orbiters_core::paths::cache_dir().join("ram-study-vr");
    let _ = STUDY_PICTURES.set(ensure_pictures(&scratch.join("pictures"))?);
    let mut settings = Settings { sessions_dir: scratch.join("sessions"), picture_folders: Vec::new(), ..Settings::default() };
    settings.appearance = AppearanceSettings { background: Background::None, ..AppearanceSettings::default() };
    settings.reduce_motion = true;
    let mut snap = idle(&settings, &[]);
    snap.steamvr.running = true;
    snap.steamvr.overlay = true;
    populate_friends(&mut snap);
    let snap = Arc::new(snap);
    ground::follow_settings(&snap.settings);
    let mut panels = Panels::new(backend, 2.0, true).with_page_worker();
    panels.recents.lister = Some(study_recents_list);
    // A kept face: read and decoded in a few milliseconds.
    panels.faces = Some(faces::Faces::with_loader(Arc::new(|job, deliver| {
        std::thread::sleep(Duration::from_millis(3));
        deliver(Some(make_synth_image(job.user.bytes().fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize)), 128, 128)), false);
    })));
    panels.history.stand_in(panels::history_sheet::sample(HISTORY_COUNT, 1_800_000_000));
    type Handles = HashMap<Zone, orbiters_openvr::OverlayHandle>;
    let make = || -> anyhow::Result<(orbiters_openvr::gpu::OverlayTextures, GpuSheetRenderer)> {
        let gpu = orbiters_openvr::gpu::OverlayTextures::new(None).map_err(|e| anyhow::anyhow!("OverlayTextures: {e}"))?;
        let sheet = GpuSheetRenderer::new(gpu.device().clone(), gpu.context().clone()).map_err(|e| anyhow::anyhow!("GpuSheetRenderer: {e}"))?;
        Ok((gpu, sheet))
    };
    let (mut gpu, mut sheet) = make()?;
    let mut handles: Handles = HashMap::new();
    // One turn of the loop, and the sheet as SteamVR would be handed it.
    let turn = |panels: &mut Panels, gpu: &mut orbiters_openvr::gpu::OverlayTextures, sheet: &mut GpuSheetRenderer, handles: &mut Handles, last: &mut Option<ID3D11Texture2D>, open: bool| -> anyhow::Result<Duration> {
        let began = Instant::now();
        let around = open.then_some(Around::QuickMenu);
        let mut places = if open { vr::quick_menu_places(0) } else { Vec::new() };
        panels.way_back(around, &mut places);
        panels.takeover_place = Some(vr::sheet_place(Zone::Takeover));
        panels.back_place = Some(vr::sheet_place(Zone::SheetBack));
        panels.view_taken = false;
        panels.set_open(around, places, &snap);
        panels.follow(&snap, 0);
        panels.menu_turn(&snap);
        panels.step_springs(0.05);
        let _ = panels.world_relay(crate::overlay::worlds::panel::Status { headset: true, ..Default::default() });
        let top = panels.all().find(|p| p.zone == Zone::SheetBack).zip(panels.takeover.as_ref()).and_then(|(b, p)| vr::page_row(b, p));
        let mut write = |panel: &Panel, changed: [u32; 4], gpu: &mut orbiters_openvr::gpu::OverlayTextures| {
            let next = handles.len() as orbiters_openvr::OverlayHandle + 1;
            let _ = gpu.write_part(*handles.entry(panel.zone).or_insert(next), panel.pixels(), panel.px[0], panel.px[1], changed);
        };
        if let Some(top) = top {
            let updated = panels.paint_vr_gpu(&snap, top, |p, changed| if !matches!(p.zone, Zone::SheetBack | Zone::Takeover) { write(p, changed, gpu) }, sheet).map_err(|e| anyhow::anyhow!("paint_vr_gpu: {e}"))?;
            if let Some((top, px)) = updated {
                let _ = gpu.render_target(1000, px[0], px[1], |_, _, dst| {
                    *last = Some(dst.clone());
                    sheet.compose_vr_sheet(dst, top)
                });
            }
        } else {
            panels.paint(&snap, |p, changed| write(p, changed, gpu));
        }
        Ok(began.elapsed())
    };
    for (page, title) in [(Sheet::Social, "Social"), (Sheet::Pictures, "Pictures"), (Sheet::Worlds, "Worlds"), (Sheet::VideoHistory, "Video history"), (Sheet::All, "All tools")] {
        for (rest_s, device_again) in [(30u64, false), (600, false), (600, true)] {
            // Whatever the case before left is closed and let go of, so that the sheet is drawn anew.
            let mut last = None;
            for _ in 0..3 {
                turn(&mut panels, &mut gpu, &mut sheet, &mut handles, &mut last, false)?;
            }
            panels.evict_idle_caches(true);
            sheet.clear_all_textures();
            let open_page = |panels: &mut Panels, first: bool| {
                if page == Sheet::Worlds {
                    panels.act(Action::Worlds, &snap, &mut super::Pressed::default());
                    if first {
                        if let Some(worlds) = panels.stage.worlds.as_mut() {
                            let (entries, images) = world_entries_and_images(WORLDS_THUMBS_CAP);
                            let _ = worlds.freeze_scroll_fixture(entries, images);
                        }
                    }
                } else {
                    panels.open_sheet(page, title, &snap);
                }
            };
            if page == Sheet::VideoHistory {
                // The newest videos', those the page opens with.
                for i in HISTORY_COUNT - 12..HISTORY_COUNT {
                    panels.stage.host.put_picture(&format!("sample{i:05}"), make_synth_image(i, 320, 180));
                }
            }
            turn(&mut panels, &mut gpu, &mut sheet, &mut handles, &mut last, true)?;
            open_page(&mut panels, true);
            for _ in 0..120 {
                turn(&mut panels, &mut gpu, &mut sheet, &mut handles, &mut last, true)?;
                std::thread::sleep(Duration::from_millis(11));
            }
            let before = pixels_of(gpu.device(), gpu.context(), last.as_ref().context("no sheet drawn")?)?;
            let name = format!("{}-{rest_s}{}", title.replace(' ', "-"), if device_again { "-device" } else { "" });
            sheet_shot(&format!("{name}-0-before"), last.as_ref(), &before)?;
            for _ in 0..5 {
                turn(&mut panels, &mut gpu, &mut sheet, &mut handles, &mut last, false)?;
            }
            panels.let_go(Instant::now() + Duration::from_secs(rest_s));
            panels.evict_idle_caches(true);
            for (_, h) in handles.drain() {
                gpu.forget(h);
            }
            gpu.forget(1000);
            sheet.clear_all_textures();
            gpu.trim();
            if device_again {
                (gpu, sheet) = make()?;
            }
            last = None;
            let mut spent = Duration::ZERO;
            let mut seen = Vec::new();
            for n in 1..=90 {
                let took = turn(&mut panels, &mut gpu, &mut sheet, &mut handles, &mut last, true)?;
                spent += took;
                if n == 1 {
                    open_page(&mut panels, false);
                }
                let now = last.as_ref().map(|t| pixels_of(gpu.device(), gpu.context(), t)).transpose()?;
                let off = now.as_ref().map_or(1.0, |now| differ(&before, now));
                if let Some(now) = now.as_ref().filter(|_| [2, 4, 8].contains(&n)) {
                    sheet_shot(&format!("{name}-turn{n}"), last.as_ref(), now)?;
                }
                seen.push((n, spent.as_secs_f64() * 1000.0, took.as_secs_f64() * 1000.0, off));
                let left = Duration::from_millis(11).saturating_sub(took);
                std::thread::sleep(left);
                spent += left;
            }
            let there = seen.iter().rposition(|s| s.3 > 0.005).map_or(0, |i| i + 1);
            let first = seen.iter().position(|s| s.3 < 1.0);
            let say = seen.get(there).map(|s| (s.0, s.1));
            println!( // i18n: not shown (a developer's harness)
                "{title:14} closed {rest_s:>3} s{}: first drawn at turn {:?}, as before at turn {}, {} ms; longest turn {:.1} ms; still off {:.2} %",
                if device_again { ", device made again" } else { "" },
                first.map(|i| seen[i].0),
                say.map_or("never".to_string(), |s| s.0.to_string()),
                say.map_or("-".to_string(), |s| format!("{:.0}", s.1)),
                seen.iter().map(|s| s.2).fold(0.0, f64::max),
                seen.last().map_or(0.0, |s| s.3 * 100.0)
            );
            emitter.checkpoint("vr_reopen", serde_json::json!({ "page": title, "rest_s": rest_s, "device_again": device_again, "turns": seen }));
        }
    }
    Ok(())
}

// --------------------------------------------------------------------------------------------- Isolates + blur bench

fn run_isolate(emitter: &mut Emitter, name: &str) -> anyhow::Result<()> {
    match name {
        "bare" => {
            emitter.checkpoint("iso_bare", serde_json::json!({}));
        }
        "egui-ctx" => {
            emitter.checkpoint("iso_egui_0", serde_json::json!({ "canvases": 0 }));
            let mut canvases: Vec<Canvas> = Vec::new();
            for step in [1usize, 5, 10] {
                while canvases.len() < step {
                    let mut c = Canvas::zoomed(320, 320, 1.0);
                    for f in 0..2 {
                        c.paint(f as f64 * 0.1, |p| {
                            p.rect_filled(egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(320.0, 320.0)), 8.0, Color32::from_rgb(20, 24, 30));
                            p.text(
                                pos2(16.0, 16.0),
                                egui::Align2::LEFT_TOP,
                                "All tools · Worlds · Social · Pictures · YouTube · Settings 0123456789",
                                egui::FontId::proportional(15.0),
                                Color32::WHITE,
                            );
                        });
                    }
                    canvases.push(c);
                }
                let atlas_sum: usize = canvases.iter().map(Canvas::atlas_bytes).sum();
                let sw_px: usize = canvases.iter().map(|c| c.ram_sw_stats().0).sum();
                let sw_tex: usize = canvases.iter().map(|c| c.ram_sw_stats().1).sum();
                emitter.checkpoint(
                    &format!("iso_egui_{step}_en"),
                    serde_json::json!({ "canvases": step, "atlas_bytes": atlas_sum, "sw_px_bytes": sw_px, "sw_tex_bytes": sw_tex }),
                );
            }
            orbiters_i18n::set_language(orbiters_i18n::Language::Ja);
            let ja_sample = "すべてのツール・ワールド・ソーシャル・写真・設定・フレンド・インスタンス・録音・翻訳・音楽・カメラ・アバター";
            for c in &mut canvases {
                for f in 2..4 {
                    c.paint(f as f64 * 0.1, |p| {
                        p.text(pos2(16.0, 60.0), egui::Align2::LEFT_TOP, ja_sample, egui::FontId::proportional(15.0), Color32::WHITE);
                    });
                }
            }
            let atlas_sum: usize = canvases.iter().map(Canvas::atlas_bytes).sum();
            let sw_tex: usize = canvases.iter().map(|c| c.ram_sw_stats().1).sum();
            emitter.checkpoint(
                "iso_egui_10_ja",
                serde_json::json!({ "canvases": canvases.len(), "atlas_bytes": atlas_sum, "sw_tex_bytes": sw_tex }),
            );
            orbiters_i18n::set_language(orbiters_i18n::Language::En);
        }
        "d3d11" => {
            desktop::init_dpi_and_winrt();
            emitter.checkpoint("iso_d3d11_0", serde_json::json!({}));
            let g1 = LookerGpu::new().map_err(|e| anyhow::anyhow!("{e}"))?;
            emitter.checkpoint("iso_d3d11_1dev", serde_json::json!({}));
            let g2 = LookerGpu::new().map_err(|e| anyhow::anyhow!("{e}"))?;
            emitter.checkpoint("iso_d3d11_2dev", serde_json::json!({}));
            let renderer = GpuSheetRenderer::new(g2.device.clone(), g2.context.clone()).map_err(|e| anyhow::anyhow!("{e}"))?;
            emitter.checkpoint("iso_d3d11_renderer", serde_json::json!({ "renderer": renderer.ram_stats() }));
            let dcomp = super::dcomp::DCompDevice::new(&g2.device).map_err(|e| anyhow::anyhow!("{e}"))?;
            let mut win = super::dcomp::DCompWindow::new(&dcomp, &g2.device, 1024, 668, false).map_err(|e| anyhow::anyhow!("{e}"))?;
            let _ = win.place(POINT { x: -16000, y: -16000 }, 255);
            let _ = win.present(&dcomp);
            emitter.checkpoint("iso_d3d11_dcomp_1024x668", serde_json::json!({}));
            win.resize(&dcomp, 1920, 1080).map_err(|e| anyhow::anyhow!("{e}"))?;
            let _ = win.present(&dcomp);
            emitter.checkpoint("iso_d3d11_dcomp_1920x1080", serde_json::json!({}));
            drop(win);
            let _ = dcomp.commit();
            unsafe {
                g2.context.ClearState();
                g2.context.Flush();
            }
            emitter.checkpoint("iso_d3d11_dcomp_dropped", serde_json::json!({}));
            drop(renderer);
            drop(dcomp);
            drop(g2);
            drop(g1);
            emitter.checkpoint("iso_d3d11_all_dropped", serde_json::json!({}));
        }
        "dx12-ground" => {
            emitter.checkpoint("iso_dx12_before", serde_json::json!({}));
            let off = orbiters_ui::offscreen::Offscreen::for_one_picture()?;
            let adapter_name = off.adapter().get_info().name;
            let backend_name = format!("{:?}", off.adapter().get_info().backend);
            emitter.checkpoint(
                "iso_dx12_device_alive",
                serde_json::json!({ "adapter": adapter_name, "backend": backend_name }),
            );
            drop(off);
            emitter.checkpoint("iso_dx12_device_dropped", serde_json::json!({}));
            let still = crate::appearance::still(
                &AppearanceSettings::default(),
                orbiters_ui::glow::Mood::Idle,
                [1024, 648],
                1.0,
            );
            let still_bytes = still.as_ref().ok().map_or(0usize, |s| s.rgba.len());
            emitter.checkpoint(
                "iso_dx12_after_still",
                serde_json::json!({ "still_ok": still.is_ok(), "still_bytes": still_bytes }),
            );
            drop(still);
            emitter.checkpoint("iso_dx12_still_dropped", serde_json::json!({}));
        }
        "i18n" => {
            use orbiters_i18n::{set_language, tr, Language};
            emitter.checkpoint("iso_i18n_en", serde_json::json!({ "sample": tr("All tools") }));
            for (tag, lang) in [
                ("ja", Language::Ja),
                ("fr", Language::Fr),
                ("es", Language::Es),
                ("pt_br", Language::PtBr),
            ] {
                set_language(lang);
                let s = tr("All tools").to_string();
                emitter.checkpoint(&format!("iso_i18n_{tag}"), serde_json::json!({ "sample": s }));
            }
            set_language(Language::En);
        }
        "bandpool" => {
            emitter.checkpoint("iso_bandpool_before", serde_json::json!({}));
            let mut c = Canvas::zoomed(1024, 668, 1.0);
            c.paint(0.0, |p| {
                p.rect_filled(egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 668.0)), 0.0, Color32::from_rgb(20, 30, 40));
            });
            emitter.checkpoint("iso_bandpool_after", serde_json::json!({}));
        }
        "translate-check" => {
            let _vr_host = crate::overlay::translate::TranslateHost::default();
            let _desk_host = super::desk_translate::Host::default();
            emitter.checkpoint("iso_translate_off", serde_json::json!({ "loaded": false }));
        }
        "blur-bench" => {
            run_blur_bench(emitter)?;
        }
        other => anyhow::bail!("unknown --isolate {other}"),
    }
    Ok(())
}

fn run_blur_bench(emitter: &mut Emitter) -> anyhow::Result<()> {
    use std::ffi::c_void;
    use windows::core::{w, Interface, PCSTR};
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::{ID3DBlob, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
    use windows::Win32::Graphics::Direct3D11::{
        ID3D11Buffer, ID3D11PixelShader, ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11SamplerState,
        ID3D11ShaderResourceView, ID3D11VertexShader, D3D11_BIND_CONSTANT_BUFFER, D3D11_BUFFER_DESC,
        D3D11_COMPARISON_NEVER, D3D11_CPU_ACCESS_WRITE, D3D11_CULL_NONE, D3D11_FILL_SOLID,
        D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_MAP_WRITE_DISCARD, D3D11_RASTERIZER_DESC, D3D11_SAMPLER_DESC,
        D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    const HLSL: &str = r#"
cbuffer BlurParams : register(b0) { float2 texel_dir; float radius; float _pad; };
struct VsOut { float4 pos : SV_POSITION; float2 uv : TEXCOORD0; };
VsOut vs_fs(uint id : SV_VertexID) {
    VsOut o; float2 uv = float2((id << 1) & 2, id & 2);
    o.uv = uv; o.pos = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0); return o;
}
Texture2D src_tex : register(t0);
SamplerState samp : register(s0);
float4 ps_kawase_down(VsOut i) : SV_TARGET {
    float2 o = texel_dir * radius;
    float4 s = src_tex.Sample(samp, i.uv) * 4.0 + src_tex.Sample(samp, i.uv - o) + src_tex.Sample(samp, i.uv + o)
             + src_tex.Sample(samp, i.uv + float2(o.x, -o.y)) + src_tex.Sample(samp, i.uv + float2(-o.x, o.y));
    return s * 0.125;
}
float4 ps_kawase_up(VsOut i) : SV_TARGET {
    float2 o = texel_dir * radius;
    float4 s = src_tex.Sample(samp, i.uv + float2(-o.x * 2.0, 0.0)) + src_tex.Sample(samp, i.uv + float2(-o.x, o.y)) * 2.0
             + src_tex.Sample(samp, i.uv + float2(0.0, o.y * 2.0)) + src_tex.Sample(samp, i.uv + float2(o.x, o.y)) * 2.0
             + src_tex.Sample(samp, i.uv + float2(o.x * 2.0, 0.0)) + src_tex.Sample(samp, i.uv + float2(o.x, -o.y)) * 2.0
             + src_tex.Sample(samp, i.uv + float2(0.0, -o.y * 2.0)) + src_tex.Sample(samp, i.uv + float2(-o.x, -o.y)) * 2.0;
    return s / 12.0;
}
float4 ps_gauss9(VsOut i) : SV_TARGET {
    static const float off[3] = { 0.0, 1.38461538, 3.23076923 };
    static const float w[3]   = { 0.22702703, 0.31621622, 0.07027027 };
    float4 c = src_tex.Sample(samp, i.uv) * w[0];
    c += src_tex.Sample(samp, i.uv + texel_dir * (off[1] * radius)) * w[1];
    c += src_tex.Sample(samp, i.uv - texel_dir * (off[1] * radius)) * w[1];
    c += src_tex.Sample(samp, i.uv + texel_dir * (off[2] * radius)) * w[2];
    c += src_tex.Sample(samp, i.uv - texel_dir * (off[2] * radius)) * w[2];
    return c;
}
"#;

    type D3DCompileFn = unsafe extern "system" fn(
        *const c_void, usize, PCSTR, *const c_void, *mut c_void, PCSTR, PCSTR, u32, u32, *mut *mut c_void, *mut *mut c_void,
    ) -> windows::core::HRESULT;

    let compile = |entry: &std::ffi::CStr, target: &std::ffi::CStr| -> anyhow::Result<Vec<u8>> {
        let module: HMODULE = unsafe { LoadLibraryW(w!("d3dcompiler_47.dll")) }?;
        let proc = unsafe { GetProcAddress(module, PCSTR(c"D3DCompile".as_ptr().cast())) }.context("D3DCompile")?;
        let f: D3DCompileFn = unsafe { std::mem::transmute(proc) };
        let mut code: Option<ID3DBlob> = None;
        let mut err: Option<ID3DBlob> = None;
        let hr = unsafe {
            f(HLSL.as_ptr().cast(), HLSL.len(), PCSTR(c"blur_bench.hlsl".as_ptr().cast()), std::ptr::null(), std::ptr::null_mut(),
              PCSTR(entry.as_ptr().cast()), PCSTR(target.as_ptr().cast()), 1 << 15, 0,
              std::ptr::from_mut(&mut code).cast(), std::ptr::from_mut(&mut err).cast())
        };
        anyhow::ensure!(hr.is_ok(), "D3DCompile failed: {hr:?}");
        let blob = code.context("null blob")?;
        Ok(unsafe { std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize()).to_vec() })
    };

    let gpu = LookerGpu::new().map_err(|e| anyhow::anyhow!("{e}"))?;
    let (dev, ctx) = (&gpu.device, &gpu.context);
    let vs_bc = compile(c"vs_fs", c"vs_4_0")?;
    let down_bc = compile(c"ps_kawase_down", c"ps_4_0")?;
    let up_bc = compile(c"ps_kawase_up", c"ps_4_0")?;
    let g9_bc = compile(c"ps_gauss9", c"ps_4_0")?;

    let (mut vs, mut ps_down, mut ps_up, mut ps_g9) = (None, None, None, None);
    unsafe {
        dev.CreateVertexShader(&vs_bc, None, Some(&mut vs))?;
        dev.CreatePixelShader(&down_bc, None, Some(&mut ps_down))?;
        dev.CreatePixelShader(&up_bc, None, Some(&mut ps_up))?;
        dev.CreatePixelShader(&g9_bc, None, Some(&mut ps_g9))?;
    }
    let (vs, ps_down, ps_up, ps_g9): (ID3D11VertexShader, ID3D11PixelShader, ID3D11PixelShader, ID3D11PixelShader) =
        (vs.unwrap(), ps_down.unwrap(), ps_up.unwrap(), ps_g9.unwrap());

    let mut cb: Option<ID3D11Buffer> = None;
    unsafe {
        dev.CreateBuffer(
            &D3D11_BUFFER_DESC { ByteWidth: 16, Usage: D3D11_USAGE_DYNAMIC, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default() },
            None, Some(&mut cb),
        )?;
    }
    let cb = cb.unwrap();
    let mut rs: Option<ID3D11RasterizerState> = None;
    unsafe { dev.CreateRasterizerState(&D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, ..Default::default() }, Some(&mut rs))? };
    let rs = rs.unwrap();
    let mut samp: Option<ID3D11SamplerState> = None;
    unsafe {
        dev.CreateSamplerState(&D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: D3D11_TEXTURE_ADDRESS_CLAMP, AddressV: D3D11_TEXTURE_ADDRESS_CLAMP, AddressW: D3D11_TEXTURE_ADDRESS_CLAMP, ComparisonFunc: D3D11_COMPARISON_NEVER, MaxLOD: f32::MAX, ..Default::default() }, Some(&mut samp))?;
    }
    let samp = samp.unwrap();

    let make_rt = |w: u32, h: u32| -> anyhow::Result<(ID3D11Texture2D, ID3D11RenderTargetView, ID3D11ShaderResourceView)> {
        let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_R8G8B8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32, CPUAccessFlags: 0, MiscFlags: 0 };
        let (mut t, mut rtv, mut srv) = (None, None, None);
        unsafe { dev.CreateTexture2D(&desc, None, Some(&mut t))?; let t = t.unwrap(); dev.CreateRenderTargetView(&t, None, Some(&mut rtv))?; dev.CreateShaderResourceView(&t, None, Some(&mut srv))?; Ok((t, rtv.unwrap(), srv.unwrap())) }
    };

    let draw_pass = |dst_rtv: &ID3D11RenderTargetView, src_srv: &ID3D11ShaderResourceView, ps: &ID3D11PixelShader, w: u32, h: u32, dx: f32, dy: f32, r: f32| {
        unsafe {
            let mut m = Default::default();
            if ctx.Map(&cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m)).is_ok() {
                std::ptr::copy_nonoverlapping([dx, dy, r, 0.0f32].as_ptr(), m.pData.cast::<f32>(), 4);
                ctx.Unmap(&cb, 0);
            }
            let vp = D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: w as f32, Height: h as f32, MinDepth: 0.0, MaxDepth: 1.0 };
            ctx.OMSetRenderTargets(Some(&[Some(dst_rtv.clone())]), None);
            ctx.RSSetState(&rs); ctx.RSSetViewports(Some(&[vp])); ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&vs, None); ctx.PSSetShader(ps, None);
            ctx.PSSetConstantBuffers(0, Some(&[Some(cb.clone())]));
            ctx.PSSetShaderResources(0, Some(&[Some(src_srv.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(samp.clone())]));
            ctx.Draw(3, 0);
            ctx.PSSetShaderResources(0, Some(&[None]));
            ctx.OMSetRenderTargets(None, None);
        }
    };

    fn time_gpu<F: FnMut()>(dev: &ID3D11Device, ctx: &ID3D11DeviceContext, iters: usize, mut work: F) -> anyhow::Result<f64> {
        use std::ffi::c_void;
        use windows::core::Interface;
        let mk = |q| -> anyhow::Result<ID3D11Query> { let mut out = None; unsafe { dev.CreateQuery(&D3D11_QUERY_DESC { Query: q, MiscFlags: 0 }, Some(&mut out)) }?; Ok(out.unwrap()) };
        let mut samples = Vec::with_capacity(iters);
        for i in 0..(iters + 8) {
            let (dj, q0, q1) = (mk(D3D11_QUERY_TIMESTAMP_DISJOINT)?, mk(D3D11_QUERY_TIMESTAMP)?, mk(D3D11_QUERY_TIMESTAMP)?);
            unsafe { ctx.Begin(&dj); ctx.End(&q0); }
            work();
            unsafe { ctx.End(&q1); ctx.End(&dj); ctx.Flush(); }
            let wait_data = |q: &ID3D11Query, buf: *mut c_void, sz: u32| loop {
                if unsafe { (ctx.vtable().GetData)(ctx.as_raw(), q.as_raw(), buf, sz, D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32) } == windows::Win32::Foundation::S_OK { break; }
                std::thread::sleep(Duration::from_micros(50));
            };
            let mut djd = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
            let (mut t0, mut t1) = (0u64, 0u64);
            wait_data(&dj, std::ptr::from_mut(&mut djd).cast(), std::mem::size_of::<D3D11_QUERY_DATA_TIMESTAMP_DISJOINT>() as u32);
            wait_data(&q0, std::ptr::from_mut(&mut t0).cast(), 8);
            wait_data(&q1, std::ptr::from_mut(&mut t1).cast(), 8);
            if i >= 8 && !djd.Disjoint.as_bool() && djd.Frequency > 0 && t1 >= t0 {
                samples.push((t1 - t0) as f64 * 1000.0 / djd.Frequency as f64);
            }
        }
        samples.sort_by(f64::total_cmp);
        Ok(samples.get(samples.len() / 2).copied().unwrap_or(0.0))
    }

    let mut results = Vec::new();
    for (label, w, h) in [("sheet_1024x648", 1024u32, 648u32), ("sheet_1408x891_vr", 1408, 891), ("1080p", 1920, 1080), ("1440p", 2560, 1440)] {
        let (_src_t, _src_rtv, src_srv) = make_rt(w, h)?;
        let (w2, h2) = ((w / 2).max(1), (h / 2).max(1));
        let (w4, h4) = ((w / 4).max(1), (h / 4).max(1));
        let (w8, h8) = ((w / 8).max(1), (h / 8).max(1));
        let (_t2, rtv2, srv2) = make_rt(w2, h2)?;
        let (_t4a, rtv4a, srv4a) = make_rt(w4, h4)?;
        let (_t4b, rtv4b, srv4b) = make_rt(w4, h4)?;
        let (_t8, rtv8, srv8) = make_rt(w8, h8)?;
        let kawase_ms = time_gpu(dev, ctx, 40, || {
            draw_pass(&rtv2, &src_srv, &ps_down, w2, h2, 1.0 / w as f32, 1.0 / h as f32, 1.5);
            draw_pass(&rtv4a, &srv2, &ps_down, w4, h4, 1.0 / w2 as f32, 1.0 / h2 as f32, 1.5);
            draw_pass(&rtv8, &srv4a, &ps_down, w8, h8, 1.0 / w4 as f32, 1.0 / h4 as f32, 1.5);
            draw_pass(&rtv4b, &srv8, &ps_up, w4, h4, 1.0 / w8 as f32, 1.0 / h8 as f32, 1.5);
        })?;
        let gauss_qtr_ms = time_gpu(dev, ctx, 40, || {
            draw_pass(&rtv4a, &src_srv, &ps_down, w4, h4, 1.0 / w as f32, 1.0 / h as f32, 1.0);
            draw_pass(&rtv4b, &srv4a, &ps_g9, w4, h4, 1.0 / w4 as f32, 0.0, 1.5);
            draw_pass(&rtv4a, &srv4b, &ps_g9, w4, h4, 0.0, 1.0 / h4 as f32, 1.5);
        })?;
        let kawase_vram = ((w2 * h2 + w4 * h4 * 2 + w8 * h8) as usize) * 4;
        let gauss_qtr_vram = ((w4 * h4 * 2) as usize) * 4;
        results.push(serde_json::json!({
            "size": label, "w": w, "h": h,
            "dual_kawase_median_ms": kawase_ms, "dual_kawase_extra_vram_bytes": kawase_vram,
            "gauss9_quarter_median_ms": gauss_qtr_ms, "gauss9_quarter_extra_vram_bytes": gauss_qtr_vram,
        }));
    }
    emitter.checkpoint("iso_blur_bench", serde_json::json!({ "results": results }));
    Ok(())
}

pub fn run(args: &[String], idle: Idle, backend: crate::backend::Ctl) -> anyhow::Result<()> {
    let mut mode = String::from("desktop");
    let mut isolate = String::from("bare");
    let mut pause = false;
    let mut out: Option<PathBuf> = None;
    let mut rendering = String::from("best");
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--mode" if i + 1 < args.len() => {
                mode = args[i + 1].clone();
                i += 2;
            }
            "--isolate" if i + 1 < args.len() => {
                isolate = args[i + 1].clone();
                i += 2;
            }
            "--rendering" if i + 1 < args.len() => {
                rendering = args[i + 1].clone();
                i += 2;
            }
            "--pause" => {
                pause = true;
                i += 1;
            }
            "--out" if i + 1 < args.len() => {
                out = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            _ => i += 1,
        }
    }
    let mut emitter = Emitter::new(pause);
    match mode.as_str() {
        "desktop" => run_desktop(&mut emitter, idle, backend)?,
        "vr" => run_vr(&mut emitter, false, idle, backend)?,
        "vr-reopen" => run_vr_reopen(&mut emitter, idle, backend)?,
        "vr-software" => run_vr(&mut emitter, true, idle, backend)?,
        "isolate" => run_isolate(&mut emitter, &isolate)?,
        "keep-times" => run_keep_times(&mut emitter, idle, backend)?,
        "best-look" => run_best_look(&mut emitter, idle, backend, rendering != "optimized")?,
        "best-steady" => run_best_steady(&mut emitter, idle, backend, rendering != "optimized")?,
        other => anyhow::bail!("unknown --mode {other}"),
    }
    emitter.write_out(out.as_deref())?;
    Ok(())
}
