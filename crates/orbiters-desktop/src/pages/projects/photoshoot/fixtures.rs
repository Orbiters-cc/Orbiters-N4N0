//! Synthetic studio previews, swatches, and catalogs for screenshot scenarios (`projects-thumbshoot-*`).
//! Never starts Unity or touches disk/network.

use super::style_pane::StyleTab;
use super::{Photoshoot, PhotoshootSession};
use egui::{ColorImage, Rect, TextureHandle, TextureOptions};
use orbiters_projects::avatars::Avatar;
use orbiters_projects::discovery::Project;
use orbiters_projects::photoshoot::{
    BackgroundItemDto, BlendshapeItemDto, CatalogPayload, FontItemDto, LightItemDto, PackageStatus, PoseItemDto,
    StartupStage, StateDto, WorkerMode, WorkerPhase, MIN_TOOLKIT_VERSION,
};
use std::collections::HashMap;
use std::time::Instant;

/// Stages a screenshot scenario for the Photoshoot modal (when `name` is a `projects-thumbshoot-*` scenario).
pub(super) fn stage_session(ctx: &egui::Context, project: &Project, avatar: &Avatar, name: &str) -> Option<Photoshoot> {
    if !name.starts_with("projects-thumbshoot-") || name.starts_with("projects-thumbshoot-hover") {
        return None;
    }

    let origin = Rect::from_center_size(ctx.content_rect().center(), egui::vec2(64.0, 64.0));
    let mut session = PhotoshootSession::new_fixture(project.clone(), avatar.clone(), origin);

    let catalog = sample_catalog(avatar);
    let mut state = catalog.initial_state.clone();
    state.body_pose_index = 1;
    state.light_preset_index = 2;
    state.background_index = 1;
    state.framing_preset = Some("Portrait".into());
    state.look_at_camera = true;
    state.selected_face_blendshapes = vec!["Smile".into(), "Wink_L".into()];

    match name {
        "projects-thumbshoot-loading" => {
            session.phase = WorkerPhase::StartingBatch { stage: StartupStage::CompilingScripts };
            session.opened_at = Instant::now() - std::time::Duration::from_secs(14);
        }
        "projects-thumbshoot-needs-package" => {
            session.phase = WorkerPhase::NeedsPackage(PackageStatus::Outdated {
                installed: "0.5.14".into(),
                required: MIN_TOOLKIT_VERSION,
            });
        }
        "projects-thumbshoot-ready" => {
            session.phase = WorkerPhase::Ready { mode: WorkerMode::Batch };
            session.catalog = Some(catalog);
            session.state = state.clone();
            session.saved_state = state;
            session.preview = Some(make_preview_texture(ctx, "ps-fix-ready", [26, 46, 58], [62, 198, 152], false, false));
            session.swatches = make_swatches(ctx);
            session.shot_colors = vec![[0.24, 0.78, 0.60], [0.95, 0.64, 0.34], [0.42, 0.56, 0.96]];
        }
        "projects-thumbshoot-effects" => {
            session.phase = WorkerPhase::Ready { mode: WorkerMode::Attached };
            state.effects.bloom.on = true;
            state.effects.bloom.amount = 1.25;
            state.effects.halftone.on = true;
            state.effects.comic_colors = 6;
            state.effects.comic_dots = true;
            state.effects.comic_dot_size = 0.4;
            state.effects.vignette.on = true;
            state.effects.vignette.amount = 0.45;
            session.catalog = Some(catalog);
            session.state = state.clone();
            session.saved_state = state;
            session.style.tab = StyleTab::Effects;
            session.preview = Some(make_preview_texture(ctx, "ps-fix-fx", [44, 24, 56], [238, 120, 178], true, false));
            session.swatches = make_swatches(ctx);
            session.shot_colors = vec![[0.94, 0.47, 0.70], [0.56, 0.44, 0.96], [0.98, 0.80, 0.32]];
        }
        "projects-thumbshoot-text" => {
            session.phase = WorkerPhase::Ready { mode: WorkerMode::Batch };
            state.text.value = "N4N0 V2".into();
            state.text.font = "Packages/orbiters.myavatar/Editor/Fonts/JetBrains_Mono/JetBrainsMono-Bold.ttf".into();
            state.text.style = "Outline".into();
            state.text.center = [0.5, 0.82];
            state.text.size = 0.16;
            state.text.color = [0.99, 0.82, 0.32, 1.0];
            session.catalog = Some(catalog);
            session.state = state.clone();
            session.saved_state = state;
            session.style.tab = StyleTab::Text;
            session.text_bounds = Some([0.28, 0.74, 0.44, 0.16]);
            session.canvas.show_card_guide = true;
            session.preview = Some(make_preview_texture(ctx, "ps-fix-text", [24, 34, 62], [88, 172, 246], false, true));
            session.swatches = make_swatches(ctx);
            session.shot_colors = vec![[0.35, 0.67, 0.96], [0.99, 0.82, 0.32], [0.30, 0.85, 0.65]];
        }
        "projects-thumbshoot-saving" => {
            session.phase = WorkerPhase::Ready { mode: WorkerMode::Batch };
            session.catalog = Some(catalog);
            session.state = state.clone();
            session.saved_state = state;
            session.uploading_for = Some(avatar.id.clone());
            session.preview = Some(make_preview_texture(ctx, "ps-fix-save", [28, 48, 52], [62, 198, 152], false, false));
            session.swatches = make_swatches(ctx);
        }
        "projects-thumbshoot-signin" => {
            session.phase = WorkerPhase::Ready { mode: WorkerMode::Batch };
            session.catalog = Some(catalog);
            session.state = state.clone();
            session.saved_state = state;
            session.style.tab = StyleTab::Background;
            session.state.background_index = 0;
            session.state.background_color = [0.14, 0.24, 0.28, 1.0];
            session.preview = Some(make_preview_texture(ctx, "ps-fix-signin", [32, 54, 62], [84, 212, 176], false, false));
            session.swatches = make_swatches(ctx);
        }
        _ => return None,
    }

    let mut ps = Photoshoot::default();
    ps.session = Some(session);
    Some(ps)
}

fn sample_catalog(avatar: &Avatar) -> CatalogPayload {
    CatalogPayload {
        avatar_name: avatar.name.clone(),
        blueprint_id: avatar.id.clone(),
        has_animator: true,
        missing_arrangement: None,
        initial_state: StateDto::default(),
        opened_state: StateDto::default(),
        poses: vec![
            PoseItemDto { display_name: "Rest".into(), asset_path: String::new(), custom: false },
            PoseItemDto { display_name: "Confident".into(), asset_path: "builtin/confident".into(), custom: false },
            PoseItemDto { display_name: "Peace".into(), asset_path: "builtin/peace".into(), custom: false },
            PoseItemDto { display_name: "Wave".into(), asset_path: "builtin/wave".into(), custom: false },
            PoseItemDto { display_name: "Arms crossed".into(), asset_path: "builtin/crossed".into(), custom: false },
            PoseItemDto { display_name: "My custom".into(), asset_path: "Assets/Custom/pose.anim".into(), custom: true },
        ],
        lights: vec![
            LightItemDto { display_name: "Studio".into() },
            LightItemDto { display_name: "Soft".into() },
            LightItemDto { display_name: "Warm".into() },
            LightItemDto { display_name: "Cool".into() },
            LightItemDto { display_name: "Backlit".into() },
            LightItemDto { display_name: "Dramatic".into() },
            LightItemDto { display_name: "Sunset".into() },
            LightItemDto { display_name: "Neon".into() },
            LightItemDto { display_name: "Night".into() },
        ],
        backgrounds: vec![
            BackgroundItemDto { display_name: "Color".into(), asset_path: String::new(), solid_color: true, custom: false },
            BackgroundItemDto { display_name: "Twilight".into(), asset_path: "builtin/twilight".into(), solid_color: false, custom: false },
            BackgroundItemDto { display_name: "Cyber Grid".into(), asset_path: "builtin/grid".into(), solid_color: false, custom: false },
            BackgroundItemDto { display_name: "Sakura".into(), asset_path: "builtin/sakura".into(), solid_color: false, custom: false },
            BackgroundItemDto { display_name: "Studio Loft".into(), asset_path: "builtin/loft".into(), solid_color: false, custom: false },
        ],
        blendshapes: vec![
            BlendshapeItemDto { name: "Smile".into(), renderer_count: 1 },
            BlendshapeItemDto { name: "Grin".into(), renderer_count: 1 },
            BlendshapeItemDto { name: "Wink_L".into(), renderer_count: 1 },
            BlendshapeItemDto { name: "Wink_R".into(), renderer_count: 1 },
            BlendshapeItemDto { name: "Surprised".into(), renderer_count: 1 },
            BlendshapeItemDto { name: "Smug".into(), renderer_count: 1 },
            BlendshapeItemDto { name: "Sleepy".into(), renderer_count: 1 },
            BlendshapeItemDto { name: "Blush".into(), renderer_count: 1 },
        ],
        fonts: vec![
            FontItemDto { asset_path: "Packages/orbiters.myavatar/Editor/Fonts/JetBrains_Mono/JetBrainsMono-Bold.ttf".into(), family_name: "JetBrains Mono".into() },
            FontItemDto { asset_path: "Packages/orbiters.myavatar/Editor/Fonts/Plaster/Plaster-Regular.ttf".into(), family_name: "Plaster".into() },
            FontItemDto { asset_path: "Packages/orbiters.myavatar/Editor/Fonts/Monoton/Monoton-Regular.ttf".into(), family_name: "Monoton".into() },
            FontItemDto { asset_path: "Packages/orbiters.myavatar/Editor/Fonts/Pirata_One/PirataOne-Regular.ttf".into(), family_name: "Pirata One".into() },
            FontItemDto { asset_path: "Packages/orbiters.myavatar/Editor/Fonts/Matemasie/Matemasie-Regular.ttf".into(), family_name: "Matemasie".into() },
            FontItemDto { asset_path: "Packages/orbiters.myavatar/Editor/Fonts/Creepster/Creepster-Regular.ttf".into(), family_name: "Creepster".into() },
        ],
    }
}

fn make_swatches(ctx: &egui::Context) -> HashMap<String, TextureHandle> {
    let mut map = HashMap::new();
    let pose_palettes = [
        ([34, 42, 54], [110, 198, 170]),
        ([38, 48, 64], [90, 214, 168]),
        ([48, 38, 62], [176, 134, 232]),
        ([34, 52, 58], [98, 198, 224]),
        ([54, 42, 42], [230, 142, 114]),
        ([42, 52, 40], [164, 218, 116]),
    ];
    for (i, (bg, rim)) in pose_palettes.iter().enumerate() {
        map.insert(format!("pose:{i}"), make_swatch_texture(ctx, &format!("ps-sw-pose-{i}"), *bg, *rim, true));
    }
    let light_palettes = [
        ([54, 60, 70], [220, 226, 238]),
        ([68, 72, 82], [238, 238, 245]),
        ([78, 56, 42], [250, 196, 132]),
        ([42, 62, 86], [134, 198, 250]),
        ([36, 44, 58], [160, 228, 214]),
        ([34, 30, 42], [220, 148, 246]),
        ([92, 50, 56], [252, 168, 118]),
        ([50, 32, 86], [112, 238, 216]),
        ([24, 30, 50], [108, 146, 236]),
    ];
    for (i, (bg, rim)) in light_palettes.iter().enumerate() {
        map.insert(format!("light:{i}"), make_swatch_texture(ctx, &format!("ps-sw-light-{i}"), *bg, *rim, true));
    }
    let bg_palettes = [
        ([38, 46, 78], [134, 102, 224]),
        ([20, 44, 58], [52, 216, 174]),
        ([78, 44, 64], [244, 168, 198]),
        ([54, 48, 44], [224, 198, 162]),
    ];
    for (i, (c1, c2)) in bg_palettes.iter().enumerate() {
        map.insert(format!("bg:{}", i + 1), make_swatch_texture(ctx, &format!("ps-sw-bg-{i}"), *c1, *c2, false));
    }
    map
}

fn make_preview_texture(ctx: &egui::Context, name: &str, bg: [u8; 3], accent: [u8; 3], halftone: bool, with_text: bool) -> TextureHandle {
    let (w, h) = (320usize, 240usize);
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let fy = y as f32 / h as f32;
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let dx = fx - 0.5;
            let dy = fy - 0.44;
            let glow = (1.0 - (dx * dx * 3.2 + dy * dy * 2.8)).clamp(0.0, 1.0);

            let mut r = bg[0] as f32 * (0.65 + 0.55 * (1.0 - fy)) + accent[0] as f32 * glow * 0.42;
            let mut g = bg[1] as f32 * (0.65 + 0.55 * (1.0 - fy)) + accent[1] as f32 * glow * 0.42;
            let mut b = bg[2] as f32 * (0.65 + 0.55 * (1.0 - fy)) + accent[2] as f32 * glow * 0.42;

            // Stylized studio avatar silhouette (head + ears + neck + shoulders)
            let head = ((fx - 0.5) / 0.135).powi(2) + ((fy - 0.37) / 0.17).powi(2) < 1.0;
            let ear_l = ((fx - 0.39) / 0.045).powi(2) + ((fy - 0.21) / 0.085).powi(2) < 1.0 && fy < 0.32;
            let ear_r = ((fx - 0.61) / 0.045).powi(2) + ((fy - 0.21) / 0.085).powi(2) < 1.0 && fy < 0.32;
            let torso = ((fx - 0.5) / 0.25).powi(2) + ((fy - 0.92) / 0.44).powi(2) < 1.0 && fy > 0.50;
            if head || ear_l || ear_r || torso {
                let rim = ((fx - 0.36).clamp(0.0, 1.0)).powf(2.0);
                let shade = 0.55 + 0.45 * (1.0 - (fx - 0.45).abs() * 2.2).clamp(0.0, 1.0);
                r = 34.0 * shade + accent[0] as f32 * (0.28 + 0.55 * rim);
                g = 38.0 * shade + accent[1] as f32 * (0.28 + 0.55 * rim);
                b = 46.0 * shade + accent[2] as f32 * (0.28 + 0.55 * rim);
                // Expressive bright eyes
                let eye_l = ((fx - 0.455) / 0.017).powi(2) + ((fy - 0.365) / 0.022).powi(2) < 1.0;
                let eye_r = ((fx - 0.545) / 0.017).powi(2) + ((fy - 0.365) / 0.022).powi(2) < 1.0;
                if eye_l || eye_r {
                    r = 240.0;
                    g = 250.0;
                    b = 255.0;
                }
            }

            if halftone {
                let dot = (((x % 6) as f32 - 2.5).powi(2) + ((y % 6) as f32 - 2.5).powi(2)).sqrt();
                if dot < 1.35 {
                    r *= 0.82;
                    g *= 0.82;
                    b *= 0.82;
                }
            }

            let idx = (y * w + x) * 4;
            rgba[idx] = r.clamp(0.0, 255.0) as u8;
            rgba[idx + 1] = g.clamp(0.0, 255.0) as u8;
            rgba[idx + 2] = b.clamp(0.0, 255.0) as u8;
            rgba[idx + 3] = 255;
        }
    }
    if with_text {
        stamp_fixture_text(&mut rgba, w, h);
    }
    let img = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
    ctx.load_texture(name, img, TextureOptions::LINEAR)
}

fn stamp_fixture_text(rgba: &mut [u8], w: usize, h: usize) {
    // 5x7 crisp bitmap glyphs for "N4N0 V2" centered inside text_bounds [0.28, 0.74, 0.44, 0.16]
    const GLYPHS: [[&str; 7]; 7] = [
        ["#...#", "##..#", "#.#.#", "#..##", "#...#", "#...#", "#...#"], // N
        ["...#.", "..##.", ".#.#.", "#..#.", "#####", "...#.", "...#."], // 4
        ["#...#", "##..#", "#.#.#", "#..##", "#...#", "#...#", "#...#"], // N
        [".###.", "#...#", "#..##", "#.#.#", "##..#", "#...#", ".###."], // 0
        [".....", ".....", ".....", ".....", ".....", ".....", "....."], // space
        ["#...#", "#...#", "#...#", "#...#", ".#.#.", ".#.#.", "..#.."], // V
        [".###.", "#...#", "....#", "..##.", ".#...", "#....", "#####"], // 2
    ];
    let scale = 3isize;
    let total_w = (7 * 6 - 1) * scale;
    let total_h = 7 * scale;
    let ox = (w as isize - total_w) / 2;
    let oy = ((h as f32 * 0.82) as isize) - total_h / 2;

    let mut mask = vec![false; w * h];
    for (gi, glyph) in GLYPHS.iter().enumerate() {
        for (ry, row) in glyph.iter().enumerate() {
            for (rx, ch) in row.bytes().enumerate() {
                if ch != b'#' {
                    continue;
                }
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = ox + (gi as isize * 6 + rx as isize) * scale + dx;
                        let py = oy + ry as isize * scale + dy;
                        if px >= 0 && px < w as isize && py >= 0 && py < h as isize {
                            mask[py as usize * w + px as usize] = true;
                        }
                    }
                }
            }
        }
    }
    // Dark outline first, then warm yellow fill
    for y in 2..h.saturating_sub(2) {
        for x in 2..w.saturating_sub(2) {
            if mask[y * w + x] {
                continue;
            }
            let mut near = false;
            'outer: for dy in -2isize..=2 {
                for dx in -2isize..=2 {
                    if mask[(y as isize + dy) as usize * w + (x as isize + dx) as usize] {
                        near = true;
                        break 'outer;
                    }
                }
            }
            if near {
                let idx = (y * w + x) * 4;
                rgba[idx] = 16;
                rgba[idx + 1] = 20;
                rgba[idx + 2] = 30;
            }
        }
    }
    for y in 0..h {
        for x in 0..w {
            if mask[y * w + x] {
                let idx = (y * w + x) * 4;
                rgba[idx] = 252;
                rgba[idx + 1] = 210;
                rgba[idx + 2] = 82;
            }
        }
    }
}

fn make_swatch_texture(ctx: &egui::Context, name: &str, bg: [u8; 3], rim: [u8; 3], silhouette: bool) -> TextureHandle {
    let (w, h) = (96usize, 72usize);
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let fy = y as f32 / h as f32;
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let t = (fx * 0.4 + (1.0 - fy) * 0.6).clamp(0.0, 1.0);
            let mut r = bg[0] as f32 * (1.0 - 0.45 * t) + rim[0] as f32 * 0.45 * t;
            let mut g = bg[1] as f32 * (1.0 - 0.45 * t) + rim[1] as f32 * 0.45 * t;
            let mut b = bg[2] as f32 * (1.0 - 0.45 * t) + rim[2] as f32 * 0.45 * t;
            if silhouette {
                let head = ((fx - 0.5) / 0.16).powi(2) + ((fy - 0.34) / 0.2).powi(2) < 1.0;
                let body = ((fx - 0.5) / 0.28).powi(2) + ((fy - 0.88) / 0.42).powi(2) < 1.0 && fy > 0.48;
                if head || body {
                    r = r * 0.35 + rim[0] as f32 * 0.55;
                    g = g * 0.35 + rim[1] as f32 * 0.55;
                    b = b * 0.35 + rim[2] as f32 * 0.55;
                }
            }
            let idx = (y * w + x) * 4;
            rgba[idx] = r.clamp(0.0, 255.0) as u8;
            rgba[idx + 1] = g.clamp(0.0, 255.0) as u8;
            rgba[idx + 2] = b.clamp(0.0, 255.0) as u8;
            rgba[idx + 3] = 255;
        }
    }
    let img = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
    ctx.load_texture(name, img, TextureOptions::LINEAR)
}
