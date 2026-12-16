//! Batch 1212 desktop window UI review scenarios (appended to the scenario list):
//! - `title-free-space-popup`: title bar with the Free space shortcut and its anchored popup open over another page;
//! - `title-free-space-narrow`: narrow title bar where the shortcut hides first without crowding N4N0's bar or window buttons;
//! - `gallery-video-tiles`: Photos & captures with video tiles of varied sizes/aspects showing centered play badges;
//! - `gallery-video-modal`: in-app video viewer modal opened from clicking a video tile in Photos & captures;
//! - `gallery-instance-pictures`: Instance popup with world thumbnail and circular profile pictures (plus letter fallback).

use super::{Page, Scenario};
use crate::controller::shares::{remote_entry, Entry, Local};
use crate::parts::quick_clean::{Capture, Row, State as CleanState, Status as CleanStatus, RECORDINGS};
use crate::worlds::Picture;
use egui::{ColorImage, TextureHandle, TextureOptions};
use orbiters_core::settings::GalleryLayout;
use std::path::{Path, PathBuf};

pub(super) const NAMES: [&str; 5] = [
    "title-free-space-popup",
    "title-free-space-narrow",
    "gallery-video-tiles",
    "gallery-video-modal",
    "gallery-instance-pictures",
];

pub(super) fn sample_clean_status() -> CleanStatus {
    use crate::controller::quick_clean::{RECORDINGS_COST, RECORDINGS_TITLE, VRCHAT_ROWS};
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    CleanStatus {
        state: CleanState::Measured,
        cache_plan: 1,
        rows: vec![
            Row {
                id: VRCHAT_ROWS[0].0.into(),
                title: VRCHAT_ROWS[0].2.into(),
                cost: VRCHAT_ROWS[0].3.into(),
                bytes: 1_540_000_000,
                default_on: true,
                vrchat: true,
                outcome: None,
            },
            Row {
                id: RECORDINGS.into(),
                title: RECORDINGS_TITLE.into(),
                cost: RECORDINGS_COST.into(),
                bytes: 620_000_000,
                default_on: true,
                vrchat: false,
                outcome: None,
            },
            Row {
                id: VRCHAT_ROWS[1].0.into(),
                title: VRCHAT_ROWS[1].2.into(),
                cost: VRCHAT_ROWS[1].3.into(),
                bytes: 280_000_000,
                default_on: false,
                vrchat: true,
                outcome: None,
            },
        ],
        captures: vec![
            Capture {
                dir: PathBuf::from("capture-1"),
                title: "After The Rain".into(), // i18n: not shown (invented fixture world name)
                bytes: 380_000_000,
                kept: false,
                made_at: now - 3 * 86_400,
            },
            Capture {
                dir: PathBuf::from("capture-2"),
                title: "New Kyoto Midnight Walk".into(), // i18n: not shown (invented fixture world name)
                bytes: 240_000_000,
                kept: false,
                made_at: now - 14 * 86_400,
            },
        ],
        vrchat_running: false,
        said: None,
        cleaned: false,
        ..Default::default()
    }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    let mut with_clean = base.clone();
    with_clean.quick_clean = sample_clean_status();

    scenarios.push(Scenario {
        name: "title-free-space-popup",
        page: Page::Settings,
        snapshot: with_clean.clone(),
        frames: 110,
        splash: false,
        open_detail: false,
        toasts: vec![],
        pointer: None,
        scroll: 0.0,
        world: None,
        home: None,
        library: None,
    });
    scenarios.push(Scenario {
        name: "title-free-space-narrow",
        page: Page::Settings,
        snapshot: with_clean,
        frames: 90,
        splash: false,
        open_detail: false,
        toasts: vec![],
        pointer: None,
        scroll: 0.0,
        world: None,
        home: None,
        library: None,
    });
    for name in ["gallery-video-tiles", "gallery-video-modal", "gallery-instance-pictures"] {
        scenarios.push(Scenario {
            name,
            page: Page::Sessions,
            snapshot: base.clone(),
            frames: 130,
            splash: false,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
}

pub(super) fn stage_app(ctx: &egui::Context, name: &str, f: u32) {
    if name == "title-free-space-popup" && f == 45 {
        crate::pages::vrchat_cache_card::open_title_popup(ctx);
    }
}

pub(super) fn stage_gallery(ctx: &egui::Context, gallery: &mut crate::pages::gallery::State, name: &str, f: u32) {
    if !matches!(name, "gallery-video-tiles" | "gallery-video-modal" | "gallery-instance-pictures") {
        return;
    }
    let dir = orbiters_core::paths::stand_ins().join("ui-window-fixture");
    if f == 0 || f == 45 {
        gallery.stage_extra(entries(&dir));
        gallery.stage_made_up_only();
        gallery.stage_layout(GalleryLayout::Rows);
        if matches!(name, "gallery-instance-pictures" | "gallery-video-modal") {
            gallery.stage_instance_pictures(
                world_thumb(ctx),
                vec![
                    ("Alex".into(), face_tex(ctx, "fixture-face-alex", [68, 168, 224], [244, 198, 120])), // i18n: not shown (fixture name)
                    ("Mika".into(), face_tex(ctx, "fixture-face-mika", [220, 96, 152], [250, 226, 186])), // i18n: not shown (fixture name)
                ],
            );
        }
    }
    if name == "gallery-video-modal" && f == 70 {
        gallery.open_card(ctx, 0);
    }
}

pub(super) fn entries(dir: &Path) -> Vec<Entry> {
    let _ = std::fs::create_dir_all(dir);
    let base = crate::controller::shares::unix("2026-12-10T02:27:00Z");
    let specs: [(&str, u32, u32, Option<f64>, u32); 4] = [
        ("video-wide", 960, 540, Some(24.0), 0),
        ("video-classic", 800, 600, Some(18.0), 1),
        ("video-tall", 540, 960, Some(7.0), 2),
        ("photo-still", 960, 540, None, 3),
    ];
    let mut out = Vec::new();
    for (i, (stem, w, h, dur, seed)) in specs.into_iter().enumerate() {
        let thumb_path = dir.join(format!("{stem}.png"));
        if !thumb_path.is_file() {
            let _ = image::save_buffer(&thumb_path, &scene(w, h, seed), w, h, image::ExtendedColorType::Rgba8);
        }
        let mut e = remote_entry(orbiters_core::shares::Item::default());
        e.remote = None;
        e.source_key = None;
        e.world_id = "wrld_00000000-0000-4000-8000-000000000111".into();
        e.world_name = "After The Rain".into(); // i18n: not shown (invented fixture world name)
        e.instance = Some("58066~hidden(usr_11111111-1111-1111-1111-111111111111)~region(eu)".into());
        e.taken = base - i as u64 * 15;
        e.picture = Some(Picture::Shot {
            path: thumb_path.clone(),
            size: std::fs::metadata(&thumb_path).map_or(0, |m| m.len()),
            width: 560,
        });
        e.size = Some([w, h]);
        if let Some(duration_s) = dur {
            let mp4 = dir.join(format!("2026-12-10 After The Rain {stem}.mp4"));
            e.key = mp4.to_string_lossy().into();
            e.people = vec!["Alex".into(), "Mika".into(), "Robin".into()]; // i18n: not shown (fixture names)
            e.local = Some(Local::Video {
                path: mp4,
                duration_s,
                notes: "Evening rain on the balcony".into(), // i18n: not shown (fixture note)
                favorite: i == 0,
            });
        } else {
            e.key = thumb_path.to_string_lossy().into();
            e.local = Some(Local::Picture(thumb_path));
        }
        out.push(e);
    }
    out
}

fn scene(w: u32, h: u32, seed: u32) -> Vec<u8> {
    let palettes = [
        ([18.0, 42.0, 74.0], [32.0, 96.0, 128.0], [120.0, 210.0, 240.0]),
        ([34.0, 26.0, 68.0], [110.0, 58.0, 132.0], [240.0, 160.0, 190.0]),
        ([22.0, 46.0, 54.0], [54.0, 122.0, 108.0], [210.0, 242.0, 185.0]),
        ([44.0, 32.0, 24.0], [164.0, 98.0, 52.0], [250.0, 214.0, 146.0]),
    ];
    let (top, bot, accent) = palettes[seed as usize % palettes.len()];
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let fy = y as f32 / h.max(1) as f32;
        for x in 0..w {
            let fx = x as f32 / w.max(1) as f32;
            let wave = 0.62 + 0.08 * (fx * 6.0 + seed as f32).sin() + 0.03 * (fx * 15.0).cos();
            let glow = (1.0 - (((fx - 0.5).powi(2) + (fy - 0.42).powi(2)).sqrt() / 0.42).min(1.0)).powi(2);
            let mut c = [0.0; 3];
            for k in 0..3 {
                c[k] = if fy > wave {
                    top[k] * 0.45 + 10.0
                } else {
                    top[k] + (bot[k] - top[k]) * fy + (accent[k] - bot[k]) * glow * 0.55
                };
            }
            out.extend([c[0].clamp(0.0, 255.0) as u8, c[1].clamp(0.0, 255.0) as u8, c[2].clamp(0.0, 255.0) as u8, 255]);
        }
    }
    out
}

fn world_thumb(ctx: &egui::Context) -> TextureHandle {
    let (w, h) = (160usize, 120usize);
    let rgba = scene(w as u32, h as u32, 3);
    let img = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
    ctx.load_texture("fixture-instance-world", img, TextureOptions::LINEAR)
}

fn face_tex(ctx: &egui::Context, id: &str, bg: [u8; 3], fg: [u8; 3]) -> TextureHandle {
    let side = 64usize;
    let mut rgba = vec![0u8; side * side * 4];
    for y in 0..side {
        for x in 0..side {
            let fx = x as f32 / side as f32;
            let fy = y as f32 / side as f32;
            let head = ((fx - 0.5).powi(2) + (fy - 0.40).powi(2)).sqrt() < 0.22;
            let shoulders = ((fx - 0.5).powi(2) / 0.14 + (fy - 0.88).powi(2) / 0.09) < 1.0;
            let col = if head || shoulders {
                fg
            } else {
                let k = 0.72 + 0.28 * (1.0 - fy);
                [(bg[0] as f32 * k) as u8, (bg[1] as f32 * k) as u8, (bg[2] as f32 * k) as u8]
            };
            let idx = (y * side + x) * 4;
            rgba[idx] = col[0];
            rgba[idx + 1] = col[1];
            rgba[idx + 2] = col[2];
            rgba[idx + 3] = 255;
        }
    }
    ctx.load_texture(id, ColorImage::from_rgba_unmultiplied([side, side], &rgba), TextureOptions::LINEAR)
}
