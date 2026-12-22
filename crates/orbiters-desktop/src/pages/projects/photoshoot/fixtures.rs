//! Synthetic studio previews, swatches, and catalogs for screenshot scenarios (`projects-thumbshoot-*`).
//! Never starts Unity or touches disk/network.

use super::style_pane::StyleTab;
use super::{Photoshoot, PhotoshootSession};
use egui::{ColorImage, Rect, TextureHandle, TextureOptions};
use orbiters_projects::avatars::Avatar;
use orbiters_projects::discovery::Project;
use orbiters_projects::photoshoot::{
    render_light_icon, BackgroundItemDto, BlendshapeItemDto, CatalogPayload, FontItemDto, LightItemDto, PackageStatus,
    PoseItemDto, StartupStage, StateDto, SwatchKey, WorkerMode, WorkerPhase, LIGHT_ICON_SIZE, MIN_TOOLKIT_VERSION,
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
    state.rotation_degrees = 35.0;
    state.tilt_degrees = 10.0;
    state.look_at_camera = true;
    state.look_with_eyes = 0.5;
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
            session.swatches = make_swatches(ctx, &catalog);
            session.catalog = Some(catalog);
            session.state = state.clone();
            session.saved_state = state;
            session.preview = Some(make_preview_texture(ctx, "ps-fix-ready", [26, 46, 58], [62, 198, 152], false, false));
            session.shot_colors = vec![[0.24, 0.78, 0.60], [0.95, 0.64, 0.34], [0.42, 0.56, 0.96]];
        }
        "projects-thumbshoot-light" => {
            session.phase = WorkerPhase::Ready { mode: WorkerMode::Batch };
            state.light_preset_index = 3; // Warm Sunset
            state.ambient_intensity = 1.15;
            state.rotation_degrees = -22.0;
            state.tilt_degrees = 0.0;
            session.swatches = make_swatches(ctx, &catalog);
            session.catalog = Some(catalog);
            session.state = state.clone();
            session.saved_state = state;
            session.style.tab = StyleTab::Light;
            session.preview = Some(make_preview_texture(ctx, "ps-fix-light", [58, 34, 28], [248, 168, 96], false, false));
            session.shot_colors = vec![[0.97, 0.66, 0.38], [0.40, 0.52, 0.88], [0.92, 0.82, 0.64]];
        }
        "projects-thumbshoot-expression" => {
            session.phase = WorkerPhase::Ready { mode: WorkerMode::Attached };
            state.rotation_degrees = 12.0;
            state.tilt_degrees = -6.0;
            session.swatches = make_swatches(ctx, &catalog);
            session.catalog = Some(catalog);
            session.state = state.clone();
            session.saved_state = state;
            session.style.tab = StyleTab::Expression;
            session.preview = Some(make_preview_texture(ctx, "ps-fix-expr", [30, 44, 58], [88, 212, 178], false, false));
            session.shot_colors = vec![[0.34, 0.83, 0.70], [0.95, 0.64, 0.34]];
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
            session.swatches = make_swatches(ctx, &catalog);
            session.catalog = Some(catalog);
            session.state = state.clone();
            session.saved_state = state;
            session.style.tab = StyleTab::Effects;
            session.preview = Some(make_preview_texture(ctx, "ps-fix-fx", [44, 24, 56], [238, 120, 178], true, false));
            session.shot_colors = vec![[0.94, 0.47, 0.70], [0.56, 0.44, 0.96], [0.98, 0.80, 0.32]];
        }
        "projects-thumbshoot-sketch" => {
            // Ink bleed and Pencil switched on, their settings open under them.
            session.phase = WorkerPhase::Ready { mode: WorkerMode::Attached };
            state.effects.ink_bleed = Some(orbiters_projects::photoshoot::EffectValueDto { on: true, amount: 0.6 });
            state.effects.ink_colors = 1;
            state.effects.pencil = Some(orbiters_projects::photoshoot::EffectValueDto { on: true, amount: 0.35 });
            session.swatches = make_swatches(ctx, &catalog);
            session.catalog = Some(catalog);
            session.state = state.clone();
            session.saved_state = state;
            session.style.tab = StyleTab::Effects;
            session.preview = Some(make_preview_texture(ctx, "ps-fix-sketch", [241, 237, 228], [29, 53, 87], false, false));
            session.shot_colors = vec![[0.11, 0.21, 0.34], [0.95, 0.93, 0.89]];
        }
        "projects-thumbshoot-lens" | "projects-thumbshoot-lens-distance" => {
            // Depth of field on, its focus and lens open under it: the focus dot on the picture, or a distance.
            let dot = name == "projects-thumbshoot-lens";
            session.phase = WorkerPhase::Ready { mode: WorkerMode::Attached };
            state.effects.depth_of_field.on = true;
            state.effects.depth_of_field.amount = 1.4;
            state.effects.lens = Some(orbiters_projects::photoshoot::LensDto {
                focus: if dot { orbiters_projects::photoshoot::FOCUS_POINT } else { orbiters_projects::photoshoot::FOCUS_DISTANCE },
                point: [0.52, 0.36],
                distance: 2.4,
                shape: if dot { 2 } else { 0 },
                ..Default::default()
            });
            session.swatches = make_swatches(ctx, &catalog);
            session.catalog = Some(catalog);
            session.state = state.clone();
            session.saved_state = state;
            session.style.tab = StyleTab::Effects;
            session.style.focus = Some(2.4);
            session.canvas.focus = Some(2.4);
            session.preview = Some(make_preview_texture(ctx, "ps-fix-lens", [30, 38, 56], [126, 178, 238], false, false));
            session.shot_colors = vec![[0.49, 0.70, 0.93], [0.12, 0.15, 0.22]];
        }
        "projects-thumbshoot-text" => {
            session.phase = WorkerPhase::Ready { mode: WorkerMode::Batch };
            state.text.value = "N4N0 V2".into();
            state.text.font = "Packages/orbiters.myavatar/Editor/Fonts/JetBrains_Mono/JetBrainsMono-Bold.ttf".into();
            state.text.style = "Outline".into();
            state.text.center = [0.5, 0.82];
            state.text.size = 0.16;
            state.text.color = [0.99, 0.82, 0.32, 1.0];
            session.swatches = make_swatches(ctx, &catalog);
            session.catalog = Some(catalog);
            session.state = state.clone();
            session.saved_state = state;
            session.style.tab = StyleTab::Text;
            session.text_bounds = Some([0.28, 0.74, 0.44, 0.16]);
            session.preview = Some(make_preview_texture(ctx, "ps-fix-text", [24, 34, 62], [88, 172, 246], false, true));
            session.shot_colors = vec![[0.35, 0.67, 0.96], [0.99, 0.82, 0.32], [0.30, 0.85, 0.65]];
        }
        "projects-thumbshoot-saving" => {
            session.phase = WorkerPhase::Ready { mode: WorkerMode::Batch };
            session.swatches = make_swatches(ctx, &catalog);
            session.catalog = Some(catalog);
            session.state = state.clone();
            session.saved_state = state;
            session.upload = Some(super::UploadAsk::shown_for_screenshots());
            session.preview = Some(make_preview_texture(ctx, "ps-fix-save", [28, 48, 52], [62, 198, 152], false, false));
        }
        "projects-thumbshoot-signin" => {
            session.phase = WorkerPhase::Ready { mode: WorkerMode::Batch };
            session.swatches = make_swatches(ctx, &catalog);
            session.catalog = Some(catalog);
            session.state = state.clone();
            session.saved_state = state;
            session.style.tab = StyleTab::Background;
            session.state.background_index = 0;
            session.state.background_color = [0.14, 0.24, 0.28, 1.0];
            session.preview = Some(make_preview_texture(ctx, "ps-fix-signin", [32, 54, 62], [84, 212, 176], false, false));
        }
        "projects-thumbshoot-refsheet" => {
            session.phase = WorkerPhase::Ready { mode: WorkerMode::Batch };
            state.ref_sheet_open = true;
            state.ref_sheet_background = [0.12, 0.13, 0.15, 1.0];
            state.ref_sheet_zoom = 1.05;
            session.swatches = make_swatches(ctx, &catalog);
            session.catalog = Some(catalog);
            session.state = state.clone();
            session.saved_state = state;
            session.style.tab = StyleTab::Background;
            session.preview = Some(make_refsheet_texture(ctx, "ps-fix-refsheet"));
        }
        // Batch 1213: a change not saved, so Discard stands beside Save where the X was; then Esc pressed over it.
        "projects-thumbshoot-pending" | "projects-thumbshoot-nudge" => {
            session.phase = WorkerPhase::Ready { mode: WorkerMode::Player };
            session.swatches = make_swatches(ctx, &catalog);
            session.catalog = Some(catalog);
            session.saved_state = state.clone();
            state.body_pose_index = 4;
            session.state = state;
            session.preview = Some(make_preview_texture(ctx, "ps-fix-pending", [26, 46, 58], [62, 198, 152], false, false));
            if name == "projects-thumbshoot-nudge" {
                session.nudged_at = Some(0.0);
            }
        }
        // Batch 1214 (ST01): the ref sheet saved, the thumbnail's turn changed and not saved: the studio stays open, says what was
        // saved, and keeps Save and Discard for the rest.
        "projects-thumbshoot-saved-rest-pending" => {
            session.phase = WorkerPhase::Ready { mode: WorkerMode::Player };
            session.swatches = make_swatches(ctx, &catalog);
            session.catalog = Some(catalog);
            state.ref_sheet_open = true;
            session.saved_state = state.clone();
            state.body_pose_index = 4;
            session.state = state;
            session.banner = Some((super::Tone::Ok, orbiters_i18n::tr!("Ref sheet saved to {path}", path = "Assets/Orbiters/RefSheet.png"))); // i18n: not shown (sample path)
            session.preview = Some(make_refsheet_texture(ctx, "ps-fix-saved-rest"));
        }
        // Batch 1234: VRChat's card under a long name with every badge, on a real picture when a developer gives one; and the picture alone.
        "projects-thumbshoot-card" | "projects-thumbshoot-card-long" | "projects-thumbshoot-picture" => {
            session.phase = WorkerPhase::Ready { mode: WorkerMode::Player };
            session.swatches = make_swatches(ctx, &catalog);
            session.catalog = Some(catalog);
            session.state = state.clone();
            session.saved_state = state;
            let given = std::env::var_os("ORBITERS_SHOT_PICTURE").and_then(|f| image::open(f).ok()); // i18n: not shown (a developer's variable)
            session.preview = Some(match given {
                Some(i) => {
                    let i = i.to_rgba8();
                    ctx.load_texture("ps-fix-card", ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw()), TextureOptions::LINEAR)
                }
                None => make_preview_texture(ctx, "ps-fix-card", [26, 46, 58], [62, 198, 152], false, false),
            });
            session.canvas.plain = name == "projects-thumbshoot-picture";
            let long = name == "projects-thumbshoot-card-long";
            session.facts = Some(orbiters_core::avatar_search::CardFacts {
                name: if long { "Nardoragon the Magnificent Extended Edition".into() } else { "Fox Prototype".into() },
                author: "SampleCreator".into(),
                android: long,
                rank: Some(if long { orbiters_core::avatar_search::Rank::Poor } else { orbiters_core::avatar_search::Rank::VeryPoor }),
            });
        }
        // How the studio reaches the avatar, when it cannot show it yet (appended, batch 1211).
        "projects-thumbshoot-no-build" => {
            session.route = super::Route::NoBuild { why: None, old_toolkit: false };
        }
        "projects-thumbshoot-no-build-old-toolkit" => {
            session.route = super::Route::NoBuild { why: None, old_toolkit: true };
        }
        "projects-thumbshoot-install-failed" => {
            session.route = super::Route::InstallFailed(orbiters_i18n::tr("The studio's download was not the expected file. Try again later.").into());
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
            PoseItemDto { display_name: "Default Pose".into(), asset_path: String::new(), custom: false },
            PoseItemDto { display_name: "Bow".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/bow_pose.anim".into(), custom: false },
            PoseItemDto { display_name: "Cyberpunk".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/cyberpunk_pose.anim".into(), custom: false },
            PoseItemDto { display_name: "Dancer Emoji".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/dancerEmoji_pose.anim".into(), custom: false },
            PoseItemDto { display_name: "Dynamic".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/dynamic_pose.anim".into(), custom: false },
            PoseItemDto { display_name: "Gassyou 100cm".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/gassyou_100cm_pose.anim".into(), custom: false },
            PoseItemDto { display_name: "Gassyou 155cm".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/gassyou_155cm_pose.anim".into(), custom: false },
            PoseItemDto { display_name: "Hero Landing".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/heroLanding_pose.anim".into(), custom: false },
            PoseItemDto { display_name: "Jackochallenge".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/jackochallenge_pose.anim".into(), custom: false },
            PoseItemDto { display_name: "Jojo 02".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/jojo02_pose.anim".into(), custom: false },
            PoseItemDto { display_name: "Sailo Moon 01".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/SailoMoon01_pose.anim".into(), custom: false },
            PoseItemDto { display_name: "Salute".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/salute_pose.anim".into(), custom: false },
            PoseItemDto { display_name: "Sleep".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/sleep_pose.anim".into(), custom: false },
            PoseItemDto { display_name: "Taiyoubanzai".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/BodyPoses/taiyoubanzai_pose.anim".into(), custom: false },
            PoseItemDto { display_name: "My custom".into(), asset_path: "Assets/Custom/pose.anim".into(), custom: true },
        ],
        lights: vec![
            LightItemDto { display_name: "Studio Soft".into() },
            LightItemDto { display_name: "Product Bright".into() },
            LightItemDto { display_name: "Dramatic Rim".into() },
            LightItemDto { display_name: "Warm Sunset".into() },
            LightItemDto { display_name: "Cool Outdoor".into() },
            LightItemDto { display_name: "High Key".into() },
            LightItemDto { display_name: "Low Key".into() },
            LightItemDto { display_name: "Cinematic Rim".into() },
            LightItemDto { display_name: "Neon Night".into() },
        ],
        backgrounds: vec![
            BackgroundItemDto { display_name: "Color".into(), asset_path: String::new(), solid_color: true, custom: false },
            BackgroundItemDto { display_name: "Forest".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/Backgrounds/forest.png".into(), solid_color: false, custom: false },
            BackgroundItemDto { display_name: "Sea".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/Backgrounds/sea.png".into(), solid_color: false, custom: false },
            BackgroundItemDto { display_name: "Seaborder".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/Backgrounds/seaborder.png".into(), solid_color: false, custom: false },
            BackgroundItemDto { display_name: "Sunset".into(), asset_path: "Packages/orbiters.toolkit/Editor/Photoshoot/Backgrounds/sunset.png".into(), solid_color: false, custom: false },
        ],
        blendshapes: vec![
            BlendshapeItemDto { name: "Smile".into(), renderer_count: 1 },
            BlendshapeItemDto { name: "Grin".into(), renderer_count: 2 },
            BlendshapeItemDto { name: "Wink_L".into(), renderer_count: 1 },
            BlendshapeItemDto { name: "Wink_R".into(), renderer_count: 1 },
            BlendshapeItemDto { name: "Happy".into(), renderer_count: 1 },
            BlendshapeItemDto { name: "Sad".into(), renderer_count: 1 },
            BlendshapeItemDto { name: "Angry".into(), renderer_count: 1 },
            BlendshapeItemDto { name: "Blush".into(), renderer_count: 2 },
        ],
        fonts: vec![
            FontItemDto { asset_path: String::new(), family_name: "Default".into() },
            FontItemDto { asset_path: "Packages/orbiters.myavatar/Editor/Fonts/Bonbon/Bonbon-Regular.ttf".into(), family_name: "Bonbon".into() },
            FontItemDto { asset_path: "Packages/orbiters.myavatar/Editor/Fonts/Creepster/Creepster-Regular.ttf".into(), family_name: "Creepster".into() },
            FontItemDto { asset_path: "Packages/orbiters.myavatar/Editor/Fonts/Diplomata/Diplomata-Regular.ttf".into(), family_name: "Diplomata".into() },
            FontItemDto { asset_path: "Packages/orbiters.myavatar/Editor/Fonts/JetBrains_Mono/JetBrainsMono-Bold.ttf".into(), family_name: "JetBrains Mono".into() },
            FontItemDto { asset_path: "Packages/orbiters.myavatar/Editor/Fonts/Matemasie/Matemasie-Regular.ttf".into(), family_name: "Matemasie".into() },
            FontItemDto { asset_path: "Packages/orbiters.myavatar/Editor/Fonts/Monoton/Monoton-Regular.ttf".into(), family_name: "Monoton".into() },
            FontItemDto { asset_path: "Packages/orbiters.myavatar/Editor/Fonts/Pirata_One/PirataOne-Regular.ttf".into(), family_name: "Pirata One".into() },
            FontItemDto { asset_path: "Packages/orbiters.myavatar/Editor/Fonts/Plaster/Plaster-Regular.ttf".into(), family_name: "Plaster".into() },
        ],
    }
}

fn make_swatches(ctx: &egui::Context, catalog: &CatalogPayload) -> HashMap<SwatchKey, TextureHandle> {
    let mut map = HashMap::new();

    // Poses: white humanoid stick figures on transparent backgrounds, matching PhotoshootIcons.CreatePoseIcon.
    for (i, pose) in catalog.poses.iter().enumerate() {
        let key = SwatchKey::pose(pose);
        let tex = make_pose_stick_figure(ctx, &format!("ps-fix-pose-{i}"), i);
        map.insert(key, tex);
    }

    // Lights: the exact real procedural 3D-lit spheres from orbiters_projects::photoshoot::render_light_icon!
    for (i, light) in catalog.lights.iter().enumerate() {
        let key = SwatchKey::light(light, i);
        if let Some(img) = render_light_icon(&light.display_name, LIGHT_ICON_SIZE) {
            let color = ColorImage::from_rgba_unmultiplied([img.width as usize, img.height as usize], &img.rgba);
            map.insert(key, ctx.load_texture(format!("ps-fix-light-{i}"), color, TextureOptions::LINEAR));
        }
    }

    // Backgrounds: crisp landscape scenes (forest, sea, seaborder, sunset).
    let bg_scenes: [([u8; 3], [u8; 3], [u8; 3]); 4] = [
        ([34, 62, 54], [76, 128, 92], [20, 42, 34]),     // Forest
        ([34, 86, 134], [92, 166, 212], [22, 56, 94]),   // Sea
        ([58, 92, 124], [142, 186, 206], [84, 72, 62]),  // Seaborder
        ([88, 46, 76], [244, 146, 84], [46, 28, 52]),    // Sunset
    ];
    for (i, bg) in catalog.backgrounds.iter().enumerate() {
        if bg.solid_color {
            continue;
        }
        let (sky, horizon, ground) = bg_scenes[(i.saturating_sub(1)) % bg_scenes.len()];
        let key = SwatchKey::background(bg, i);
        map.insert(key, make_landscape_bg(ctx, &format!("ps-fix-bg-{i}"), sky, horizon, ground, i));
    }

    map
}

/// Draws a white humanoid stick figure on a transparent 96×96 canvas (matching `PhotoshootIcons.CreatePoseIcon`).
fn make_pose_stick_figure(ctx: &egui::Context, name: &str, variant: usize) -> TextureHandle {
    let s = 96usize;
    let mut rgba = vec![0u8; s * s * 4];

    // Normalized skeleton coordinates (x: 0..1 left->right, y: 0..1 top->bottom) for distinct pose shapes.
    #[rustfmt::skip]
    let poses: [([f32; 2], [f32; 2], [f32; 2], [f32; 2], [f32; 2], [f32; 2], [f32; 2], [f32; 2], [f32; 2]); 8] = [
        // (head, chest, hips, l_elbow, l_hand, r_elbow, r_hand, l_foot, r_foot)
        ([0.50, 0.18], [0.50, 0.36], [0.50, 0.56], [0.34, 0.44], [0.32, 0.58], [0.66, 0.44], [0.68, 0.58], [0.40, 0.86], [0.60, 0.86]), // Standing
        ([0.46, 0.28], [0.52, 0.42], [0.54, 0.58], [0.36, 0.48], [0.28, 0.60], [0.64, 0.52], [0.56, 0.64], [0.44, 0.86], [0.62, 0.86]), // Bow
        ([0.52, 0.18], [0.50, 0.35], [0.48, 0.55], [0.32, 0.32], [0.22, 0.44], [0.68, 0.36], [0.78, 0.24], [0.36, 0.86], [0.64, 0.86]), // Cyberpunk
        ([0.52, 0.18], [0.50, 0.36], [0.52, 0.56], [0.32, 0.28], [0.22, 0.18], [0.68, 0.44], [0.78, 0.32], [0.36, 0.84], [0.64, 0.82]), // Dancer
        ([0.46, 0.22], [0.50, 0.38], [0.52, 0.56], [0.30, 0.34], [0.18, 0.26], [0.70, 0.42], [0.82, 0.52], [0.30, 0.84], [0.72, 0.84]), // Dynamic
        ([0.50, 0.20], [0.50, 0.38], [0.50, 0.58], [0.36, 0.46], [0.48, 0.42], [0.64, 0.46], [0.52, 0.42], [0.42, 0.86], [0.58, 0.86]), // Gassyou
        ([0.50, 0.18], [0.50, 0.36], [0.50, 0.56], [0.34, 0.46], [0.32, 0.60], [0.68, 0.30], [0.58, 0.20], [0.42, 0.86], [0.58, 0.86]), // Salute
        ([0.50, 0.20], [0.50, 0.38], [0.50, 0.58], [0.30, 0.28], [0.20, 0.14], [0.70, 0.28], [0.80, 0.14], [0.40, 0.86], [0.60, 0.86]), // Banzai
    ];

    let (head, chest, hips, le, lh, re, rh, lf, rf) = poses[variant % poses.len()];
    let p = |v: [f32; 2]| (v[0] * s as f32, v[1] * s as f32);
    let draw_seg = |buf: &mut [u8], a: [f32; 2], b: [f32; 2], rad: f32| {
        let (ax, ay) = p(a);
        let (bx, by) = p(b);
        let steps = ((bx - ax).hypot(by - ay) * 2.0).ceil().max(1.0) as usize;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            paint_white_disc(buf, s, ax + (bx - ax) * t, ay + (by - ay) * t, rad);
        }
    };

    let thick = 3.2;
    draw_seg(&mut rgba, head, chest, thick);
    draw_seg(&mut rgba, chest, hips, thick);
    draw_seg(&mut rgba, chest, le, thick);
    draw_seg(&mut rgba, le, lh, thick);
    draw_seg(&mut rgba, chest, re, thick);
    draw_seg(&mut rgba, re, rh, thick);
    draw_seg(&mut rgba, hips, lf, thick);
    draw_seg(&mut rgba, hips, rf, thick);
    let (hx, hy) = p(head);
    paint_white_disc(&mut rgba, s, hx, hy, 7.5);

    let img = ColorImage::from_rgba_unmultiplied([s, s], &rgba);
    ctx.load_texture(name, img, TextureOptions::LINEAR)
}

fn paint_white_disc(rgba: &mut [u8], size: usize, cx: f32, cy: f32, radius: f32) {
    let min_x = (cx - radius - 1.5).floor().max(0.0) as usize;
    let max_x = (cx + radius + 1.5).ceil().min((size - 1) as f32) as usize;
    let min_y = (cy - radius - 1.5).floor().max(0.0) as usize;
    let max_y = (cy + radius + 1.5).ceil().min((size - 1) as f32) as usize;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let d = (x as f32 - cx).hypot(y as f32 - cy);
            let a = (radius + 0.7 - d).clamp(0.0, 1.0);
            if a > 0.0 {
                let idx = (y * size + x) * 4;
                let next_a = (a * 255.0).round() as u8;
                if next_a > rgba[idx + 3] {
                    rgba[idx] = 248;
                    rgba[idx + 1] = 248;
                    rgba[idx + 2] = 250;
                    rgba[idx + 3] = next_a;
                }
            }
        }
    }
}

fn make_landscape_bg(
    ctx: &egui::Context,
    name: &str,
    sky: [u8; 3],
    horizon: [u8; 3],
    ground: [u8; 3],
    seed: usize,
) -> TextureHandle {
    let (w, h) = (168usize, 116usize);
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let fy = y as f32 / h as f32;
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let ridge = 0.56 + 0.08 * ((fx * 6.5 + seed as f32 * 1.4).sin()) + 0.04 * ((fx * 15.0 + seed as f32).cos());
            let (mut r, mut g, mut b) = if fy < ridge {
                let t = (fy / ridge).powf(1.4);
                (
                    sky[0] as f32 * (1.0 - t) + horizon[0] as f32 * t,
                    sky[1] as f32 * (1.0 - t) + horizon[1] as f32 * t,
                    sky[2] as f32 * (1.0 - t) + horizon[2] as f32 * t,
                )
            } else {
                let t = ((fy - ridge) / (1.0 - ridge)).clamp(0.0, 1.0);
                (
                    ground[0] as f32 * (0.7 + 0.3 * (1.0 - t)) + horizon[0] as f32 * 0.14 * (1.0 - t),
                    ground[1] as f32 * (0.7 + 0.3 * (1.0 - t)) + horizon[1] as f32 * 0.14 * (1.0 - t),
                    ground[2] as f32 * (0.7 + 0.3 * (1.0 - t)) + horizon[2] as f32 * 0.14 * (1.0 - t),
                )
            };
            // Subtle sun/moon disc on sunset/sea
            let sx = 0.25 + (seed % 3) as f32 * 0.25;
            let sy = 0.32;
            let d = ((fx - sx) * 1.45).hypot(fy - sy);
            if d < 0.22 && fy < ridge {
                let glow = (1.0 - d / 0.22).powi(2) * 0.55;
                r += (255.0 - r) * glow;
                g += (240.0 - g) * glow;
                b += (210.0 - b) * glow;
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

fn make_refsheet_texture(ctx: &egui::Context, name: &str) -> TextureHandle {
    let (w, h) = (384usize, 216usize);
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let fy = y as f32 / h as f32;
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let mut r = 30.0_f32;
            let mut g = 33.0_f32;
            let mut b = 38.0_f32;
            // Three figure silhouettes: Front (0.20), Back (0.50), Side (0.80)
            for (vi, cx) in [0.20_f32, 0.50, 0.80].iter().enumerate() {
                let body_w = if vi == 2 { 0.055 } else { 0.075 };
                let head = ((fx - cx) / 0.042).powi(2) + ((fy - 0.24) / 0.075).powi(2) < 1.0;
                let torso = ((fx - cx) / body_w).powi(2) + ((fy - 0.50) / 0.19).powi(2) < 1.0 && fy > 0.30;
                let legs = (fx - cx).abs() < body_w * 0.72 && fy >= 0.64 && fy < 0.86;
                if head || torso || legs {
                    r = 68.0 + vi as f32 * 8.0;
                    g = 112.0 + vi as f32 * 6.0;
                    b = 104.0 + vi as f32 * 8.0;
                }
            }
            let idx = (y * w + x) * 4;
            rgba[idx] = r as u8;
            rgba[idx + 1] = g as u8;
            rgba[idx + 2] = b as u8;
            rgba[idx + 3] = 255;
        }
    }
    let img = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
    ctx.load_texture(name, img, TextureOptions::LINEAR)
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
