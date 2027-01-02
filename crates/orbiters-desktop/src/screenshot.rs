//! `orbiters-desktop --screenshot <out folder> [--sessions <folder>] [--raw <folder>] [--scale <factor>] [--only <name>]
//! [--height <points>] [--width <points>] [--extend <frames>] [--sequence <frames>]`
//! renders the interface offscreen in several states and writes one PNG per state, for visual review without a
//! window. The controller is not started: the snapshots are made up, the session library is real. `--only e2e`
//! instead records a real test pattern through the worker, driven by synthetic clicks, with avatar parameters
//! from a stand-in VRChat (OSC on the loopback interface, current values from its OSCQuery tree). The end-to-end
//! runs click controls found by their labels where the last frame drew them, and wait on what the app shows or the
//! controller says (each wait with a time limit), never on fixed coordinates or delays. `--extend` runs each scenario that
//! many frames past its shot and `--sequence` writes its last frames too (`<name>-<frame>.png`), to check a motion frame
//! by frame (a window closing back into its card).
//!
//! Startup data that may be cleaned or rewritten lives in private settings/cache/local-data folders, seeded with
//! small copies. Capture libraries and VRChat pictures are read in place; thumbnail-cache writes are disabled by
//! the harness bootstrap. Explicit end-to-end capture operations are separate from the default scenario set.
//! The harness once refreshed the VRChat pictures'
//! index in the person's cache with the harness's settings, which name no picture folder, so every picture of the
//! folders the person added (2 TB on Enzo's archive disk) left the index, and the app read them all again.

use crate::app::App;
use crate::backend::{Ctl, Local};
use crate::controller::{self, Controller};
use crate::pages::Page;
use crate::state::{CaptureState, Snapshot};
use anyhow::Context as _;
use egui::{pos2, vec2, Event, Pos2, RawInput, Rect, Vec2, ViewportId, ViewportInfo};
use orbiters_core::protocol::{coverage, CaptureStats, CoverageMap, SpoutSourceInfo};
use orbiters_core::settings::Settings;
use orbiters_core::vrchat_log::WorldState;
use orbiters_n4n0_core::menu::Page as MenuPage;
use orbiters_ui::offscreen::{save_png, Offscreen};
use orbiters_ui::{toast, widgets};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod dashboard;
mod devices;
mod floating;
pub(crate) mod orbit;
mod gallery_layouts;
mod device_pictures;
mod gallery_folders;
mod gallery_assets;
mod gallery_talk;
mod projects_panel;
mod made_on;
mod projects_elsewhere;
mod editor;
mod capture_background;
mod splat_export;
mod splats_select;
mod splats_bar;
mod capture_actions;
mod pause_resume;
mod first_picture;
mod language_live;
mod theme_live;
mod vrchat_login;
mod live_cards;
pub(crate) mod launcher;
mod groups;
mod launcher_real;
mod vrchat_kept;
mod vr_audio;
mod vrchat_bridge;
mod worlds_overlay;
mod quiet_prompt;
mod chat_bar;
mod settings_r21;
pub(crate) mod appearance;
mod avatar_gun;
mod usage_live;
mod b1252_figure;
pub(crate) mod b1252_home;
mod b1260_quick;
mod b1260_people;
mod b1260_avatar;
mod b1317_shapes;
pub(crate) mod b1329_own_menu;
mod b1260_wear;
mod b1261_logo;
mod b1284_desktop;
mod b1306_hand;
mod b1264_worn;
mod b1282_new_year;
mod b1291_menus;
mod public_avatars;
mod social;
mod photos_capture;
mod ui_window;
mod overlay_look;
mod b1213_window;
mod b1214_db;
mod b1214_fpv;
mod b1214_events;
mod b1215_groups;
mod b1215_events;
mod b1214_clean;
mod b1215_auto;
mod b1214_studio;
mod b1214_updates;
mod b1215_misc;
mod mac_video;
mod b1215_optim;
mod b1215_issues;
mod b1216_headset;
mod b1216_shell;
mod b1216_issues;
mod b1223_prod;
mod b1216_changelog;
mod b1246_downloads;
mod b1217_player_light;
mod b1227_truth;
mod b1233_vr_settings;
mod b1304_where;
mod b1235_play_space;
mod b1235_quality;
mod b1229_measure;
mod b1235_tools;
mod b1236_other_tools;
mod b1235_effects;
mod b1237_automation;
mod b1239_play;
mod b1246_automations;
mod b1239_toasts;
mod b1239_download;
mod b1237_calls;
pub(crate) mod b1239_person;
mod mac_b1221_ui2;
mod mac_b1222;
mod mac_b1253_vr;
mod mac_b1268_vr_wifi;
#[cfg(target_os = "macos")]
mod mac_headset_panel;
mod b1227_guide;
mod b1218_link;
mod capture_3d_window;
mod b1219_tools;
mod b1233_tools;
pub(crate) mod b1233_groups_3d;
pub(crate) mod b1260_graph;
pub(crate) mod b1329_common;
mod b1299_morph;
mod b1310_popup;
mod b1314_home;
mod b1332_gallery;
mod b1308_launching;
mod b1233_rows;
mod b1234_rows;
mod b1292_small;
mod b1219_social_player;
mod b1220_desktop_polish;
mod b1222_desktop_ux_trim;

pub(crate) use crate::developer_run::crate_folder;

/// The part of Photos & captures' capture element a scene of the old Capture tab opens it on (REQUEST21 5).
fn capture_part(name: &str) -> Option<crate::pages::capture::Part> {
    use crate::pages::capture::Part;
    if name.starts_with("capture-vrchats") {
        Some(Part::Vrchats)
    } else if name.starts_with("capture-") || matches!(name, "b1246-mic-off" | "b1246-mic-missing") {
        Some(Part::Actions)
    } else if name.starts_with("projects-avatars") || matches!(name, "projects-choice" | "projects-ready" | "projects-capture") {
        Some(Part::Needs)
    } else {
        None
    }
}

/// What the interface shows of a VRChat on the network, as a Mac sees it.
fn network_snapshot(base: &crate::state::Snapshot, link: crate::state::LanLink) -> crate::state::Snapshot {
    use orbiters_core::lan::FoundVrchat;
    use std::net::Ipv4Addr;
    let quest = FoundVrchat { name: "VRChat-Client-A1B2C3".into(), device: Some("Quest-3".into()), ip: Ipv4Addr::new(192, 168, 1, 23), query_port: 49152, osc_port: Some(9000) };
    let pc = FoundVrchat { name: "VRChat-Client-D4E5F6".into(), device: Some("DESKTOP-4F2K".into()), ip: Ipv4Addr::new(192, 168, 1, 40), query_port: 51120, osc_port: None };
    let mut snapshot = base.clone();
    let connected = link == crate::state::LanLink::Connected;
    *snapshot.lan = crate::state::LanStatus {
        link,
        found: match link {
            crate::state::LanLink::Looking | crate::state::LanLink::NotAllowed => Vec::new(),
            crate::state::LanLink::Connected => vec![quest.clone()],
            _ => vec![quest.clone(), pc],
        },
        peer: connected.then_some(quest.ip),
        peer_label: connected.then(|| quest.label()),
        this_computer: Some(Ipv4Addr::new(192, 168, 1, 134)),
    };
    snapshot.vrchat.running = connected;
    snapshot.vrchat.remote = connected;
    snapshot.vrchat.world = Default::default();
    snapshot
}

struct Scenario {
    name: &'static str,
    page: Page,
    snapshot: Snapshot,
    /// Frames rendered at 60 fps before the capture.
    frames: u32,
    open_detail: bool,
    toasts: Vec<(toast::Kind, &'static str)>,
    pointer: Option<Pos2>,
    /// Points the page is scrolled down by (a mouse wheel over it, half a second before the capture).
    scroll: f32,
    /// The Visited worlds page: a world opened, and what happens in it.
    world: Option<WorldShot>,
    /// Home with one of its features' pages open ([`stage_home`]).
    home: Option<HomeShot>,
    /// The Sessions page's storage popover, or a session's detail picked by what it is.
    library: Option<LibraryShot>,
}

/// On the Sessions page: the storage popover (its overview, or its confirmation with the captures without a 3D view
/// chosen too), or the detail of a reconstructed session that still has its capture files (with "Keep only the 3D view"
/// asked), or of one reduced to its 3D view.
#[derive(Clone, Copy)]
enum LibraryShot {
    Storage { confirming: bool },
    Trim { asking: bool },
    ViewOnly,
}

/// One of Home's pages open: with the overlay's sample content (a search typed, its results), or as it opens.
#[derive(Clone, Copy)]
struct HomeShot {
    page: MenuPage,
    samples: bool,
}

/// In a world's page (the one with the most captures, or with `pictures` the most pictures): pictures picked or shown
/// large, and what this member already shared.
#[derive(Clone, Default)]
struct WorldShot {
    pictures: bool,
    select: usize,
    view: Option<usize>,
    maps: Option<crate::state::MapsMine>,
}

/// Main copied mutable startup inputs into private roots before panic logging or any Controller/App. Large
/// capture libraries are read in place, optionally from ORBITERS_HARNESS_FIXTURES, through screenshot Settings.
fn sandbox_user_data() -> anyhow::Result<(PathBuf, Vec<PathBuf>)> {
    let roots = orbiters_core::paths::roots().context("screenshots require the harness bootstrap")?;
    let root = roots.config.parent().context("private root")?.to_path_buf();
    let folders: Vec<PathBuf> = std::env::var("ORBITERS_SCREENSHOT_PICTURE_FOLDERS")
        .unwrap_or_default().split(';').filter(|s| !s.trim().is_empty()).map(|s| PathBuf::from(s.trim())).collect();
    if !folders.is_empty() {
        Settings { picture_folders: folders.clone(), ..Settings::default() }.save_to(&roots.config.join("settings.json"))?;
    }
    Ok((root, folders))
}

/// Writes where text no longer fits when the run ends, however it ends.
struct TextReport(PathBuf);

impl Drop for TextReport {
    fn drop(&mut self) {
        if let Err(e) = std::fs::write(&self.0, orbiters_ui::text_audit::report()) {
            eprintln!("{}: {e}", self.0.display());
        }
    }
}

pub fn run(args: &[String]) -> anyhow::Result<()> {
    let (sandbox, picture_folders) = sandbox_user_data()?;
    eprintln!("screenshots: settings and caches in {}", sandbox.display());
    shots(args, picture_folders)
}

fn shots(args: &[String], picture_folders: Vec<PathBuf>) -> anyhow::Result<()> {
    let out =
        PathBuf::from(args.first().context("usage: --screenshot <out folder> [--real-data] [--sessions <folder>] [--raw <folder>] [--scale <factor>] [--only <name>]")?);
    let (sessions, raw) = crate::harness::screenshot_library().context("screenshots require library inputs from the harness bootstrap")?;
    let mut settings = Settings { picture_folders, sessions_dir: sessions.clone(), raw_captures_dir: raw.clone(), ..Settings::default() };
    // Every card is answered: each shows in its own scene ("consent-…") alone.
    settings.usage = orbiters_core::settings::UsageSettings::answer(true);
    settings.diagnostics = orbiters_core::settings::DiagnosticsSettings::answer(true);
    settings.consent = orbiters_core::settings::ConsentSettings { world_told: true, ..Default::default() };
    let mut scale = 1.0f32;
    let mut height = 820.0f32;
    let mut width = 1280.0f32;
    let mut only: Option<String> = None;
    let mut layers = None;
    let mut frames = Frames::default();
    let mut text_report = None;
    crate::audio_devices::made_up_mics();
    let mut it = args[1..].iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            // Taken by the harness's start (`harness::REAL_DATA`).
            "--real-data" => {}
            "--sessions" => settings.sessions_dir = PathBuf::from(it.next().context("--sessions <folder>")?),
            "--raw" => settings.raw_captures_dir = PathBuf::from(it.next().context("--raw <folder>")?),
            "--scale" => scale = it.next().context("--scale <factor>")?.parse()?,
            "--only" => only = Some(it.next().context("--only <name>")?.clone()),
            // No pictures and no GPU: every frame of every scene laid out, and its layers looked at; a part of the scenes
            // (`1/4`: those of every fourth).
            "--layers" => layers = Some(it.next().and_then(|part| part.split_once('/').map(|(n, of)| (n.parse::<usize>(), of.parse::<usize>()))).context("--layers <n>/<of>")?),
            "--height" => height = it.next().context("--height <points>")?.parse()?,
            "--width" => width = it.next().context("--width <points>")?.parse()?,
            "--extend" => frames.extend = it.next().context("--extend <frames>")?.parse()?,
            "--sequence" => frames.sequence = it.next().context("--sequence <frames>")?.parse()?,
            // In any language, whatever is chosen; and where its text no longer fits.
            "--language" => {
                let tag = it.next().context("--language <en, ja, fr, es, pt-BR, ko, pl, zh-Hans, ru, de or en-x-furry>")?;
                let language = orbiters_i18n::normalize(tag).with_context(|| format!("{tag} is not a language of the website"))?;
                orbiters_i18n::pin_language(language);
                orbiters_ui::fonts::prefer_language(language.tag());
            }
            // Any scene in a look of Settings, Appearance.
            "--appearance" => settings.appearance = it.next().and_then(|l| crate::appearance::parse(l)).context("--appearance <palette>[:<font>[:<background>[:<its colours>]]]")?,
            // And with these corners, elements and frames, by the names the settings have.
            "--looks" => {
                let named = it.next().context("--looks <corners>:<elements>:<frames>")?;
                let mut parts = named.split(':').map(serde_json::Value::from);
                let mut next = || parts.next().context("--looks <corners>:<elements>:<frames>");
                let a = &mut settings.appearance;
                (a.corners, a.elements, a.frames) = (Some(serde_json::from_value(next()?)?), Some(serde_json::from_value(next()?)?), Some(serde_json::from_value(next()?)?));
            }
            "--optimized" => settings.orbit.rendering = orbiters_core::settings::MenuRendering::Optimized,
            "--text-report" => {
                text_report = Some(TextReport(PathBuf::from(it.next().context("--text-report <file>")?)));
                orbiters_ui::text_audit::turn_on();
            }
            "--glass" => orbiters_ui::glass::study(it.next().and_then(|w| orbiters_ui::glass::Study::parse(w)).context("--glass <solid|clear|panel|frosted>[,...]")?),
            other => anyhow::bail!("unknown option {other}"),
        }
    }
    let _text_report = text_report;
    // `ORBITERS_SHOT_BACKGROUND=<picture>`: any scene, over that picture of one's own.
    if let Some(picture) = std::env::var_os("ORBITERS_SHOT_BACKGROUND") {
        settings.appearance.background = orbiters_core::appearance::Background::Picture;
        settings.appearance.picture = crate::wallpaper_picture::keep(Path::new(&picture)).map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    // A scene's picture never depends on when a thread finished: a sheet's ground is made before it is painted on.
    crate::overlay::orbit::ground::make_at_once(true);
    crate::overlay::orbit::ground::follow_settings(&settings);
    crate::overlay::orbit::panels::set_style(&crate::appearance::orbit(&settings));
    std::fs::create_dir_all(&out)?;
    if only.as_deref() == Some("e2e") {
        return e2e(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("splats-3d") {
        return splats_3d(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("splats-select") {
        return splats_select::shots(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("capture-actions-select") {
        return capture_actions::select(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("capture-actions-tint") {
        return capture_actions::tint(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("capture-wearer") {
        return capture_actions::wearer(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("chat-bar") {
        return chat_bar::shots(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("chat-cards") {
        return chat_bar::cards_shots(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("language-live") {
        return language_live::walk(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("theme-live") {
        return theme_live::walk(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("made-on") {
        return made_on::walk(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("first-picture") {
        return first_picture::walk(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("pause-resume") {
        return pause_resume::walk(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("capture-actions") {
        return capture_actions::walk(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("splat-export") {
        return splat_export::shots(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("splat-export-cpu") {
        return splat_export::shots_cpu(&out, &settings, scale);
    }
    if only.as_deref() == Some("editor-3d") {
        return editor::three_d(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("editor-3d-live") {
        return editor::three_d_live(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("live-cards") {
        return live_cards::walk(&mut capture_3d_window::offscreen()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("capture-3d-window") {
        return capture_3d_window::walk(&mut capture_3d_window::offscreen()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("capture-background") {
        return capture_background::walk(&mut capture_3d_window::offscreen()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("edit3d-depth") {
        return editor::three_d_depth(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("edit3d-lamps") {
        return editor::three_d_lamps(&mut capture_3d_window::offscreen()?, &out, &settings, scale, vec2(width, height));
    }
    if only.as_deref() == Some("e2e-cleanup") {
        return e2e_cleanup(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("e2e-reconstruct") {
        return e2e_reconstruct(&mut Offscreen::new()?, &out, &settings, scale);
    }
    if only.as_deref() == Some("overlay") {
        return overlay_shots(&out, &settings);
    }
    if only.as_deref() == Some("orbit-behaviour") {
        return orbit::behaviour_shots(&out);
    }
    if only.as_deref() == Some("orbit") {
        return orbit::shots(&out);
    }
    // Mac pass of 2026-12-21: the panels around VRChat's menus as a Mac's screen has them, every language, in the run's look.
    if only.as_deref() == Some("orbit-mac") {
        return orbit::mac_b1221_shots(&out, settings.orbit.rendering);
    }
    // The headset's page of settings, every language, both looks, in the font of `--appearance` (the app's own without it).
    if only.as_deref() == Some("orbit-settings") {
        return orbit::settings_page_shots(&out);
    }
    // Ask N4N0's page with the assistant's actions (REQUEST20 6): made-up sentences, names and actions.
    if only.as_deref() == Some("orbit-r20-ask") {
        return orbit::r20_ask_shots(&out);
    }
    // The FPS booster's sheet alone (REQUEST15 4).
    if only.as_deref() == Some("orbit-booster") {
        return orbit::booster_shots(&out);
    }
    if only.as_deref() == Some("orbit-caption") {
        return orbit::caption_shots(&out);
    }
    if only.as_deref() == Some("orbit-r15") {
        return orbit::r15_shots(&out);
    }
    if only.as_deref() == Some("orbit-camera-b1206") {
        return orbit::b1206_camera_shots(&out);
    }
    if only.as_deref() == Some("orbit-camera") {
        return orbit::camera_shots(&out);
    }
    if only.as_deref() == Some("orbit-camera-b1209") {
        return orbit::b1209_kit_shots(&out);
    }
    if only.as_deref() == Some("b1213-social-media") {
        return orbit::b1213_social_media_shots(&out);
    }
    if only.as_deref() == Some("b1331-links") {
        return orbit::b1331_link_shots(&out);
    }
    // Batch 1218: the VRChat link question over the game, headset and desktop overlay, every language.
    if only.as_deref() == Some("b1308-cards") {
        return b1308_launching::cards(&out);
    }
    if only.as_deref() == Some("vrchat-link") {
        return b1218_link::shots(&out);
    }
    if only.as_deref() == Some("b1211-social") {
        return orbit::b1211_social_shots(&out);
    }
    if only.as_deref() == Some("r18-share") {
        return orbit::r18_share_shots(&out);
    }
    // Request20: the world notice made discreet, before and after.
    if only.as_deref() == Some("quiet-prompt") {
        return quiet_prompt::shots(&out);
    }
    // Batch 1203: the corner cards over desktop VRChat with a menu open, and their keys' caps.
    #[cfg(windows)]
    if only.as_deref() == Some("notice-desk") {
        return quiet_prompt::notice_desk_shots(&out);
    }
    if only.as_deref() == Some("explorer") {
        return orbit::explorer_shots(&out);
    }
    if only.as_deref() == Some("r19-history") {
        return orbit::r19_history_shots(&out);
    }
    // The avatar gun's picker sheet and the hit player's card faces (made-up lists, avatars and names).
    if only.as_deref() == Some("avatar-gun") {
        return orbit::avatar_gun_shots(&out);
    }
    // Public Avatars' sheet in the menus (made-up avatars and names), batch 1201 E.
    if only.as_deref() == Some("public-avatars") {
        return public_avatars::sheet_shots(&out);
    }
    if let Some(refs) = only.as_deref().and_then(|o| o.strip_prefix("orbit-vr=")) {
        return orbit::vr_shots(&out, std::path::Path::new(refs));
    }
    if only.as_deref() == Some("splats-bar") {
        return splats_bar::shots(&out);
    }
    if only.as_deref() == Some("floating") {
        return floating::shots(&out, &settings);
    }
    #[cfg(windows)]
    if only.as_deref() == Some("mismatch") {
        return orbit::mismatch_shots(&out);
    }
    if only.as_deref() == Some("asktoggle") {
        orbit::asktoggle_shots(&out)?;
        return crate::overlay::menu_pages::asktoggle_pictures(&out);
    }
    if only.as_deref() == Some("b1201-c") {
        return orbit::b1201c_shots(&out);
    }
    if only.as_deref() == Some("b1201-c5") {
        return orbit::b1201c5_shots(&out);
    }
    if only.as_deref() == Some("b1264-menus") {
        return orbit::b1264_menus::shots(&out);
    }
    if only.as_deref() == Some("b1295-menus") {
        return orbit::b1295_menus::shots(&out);
    }
    if only.as_deref() == Some("b1264-update") {
        return orbit::b1264_menus::update_shots(&out);
    }
    if only.as_deref() == Some("b1218-tools") {
        return orbit::b1218_tools_shots(&out);
    }
    // Batch 1233: VR settings' sheet in every state, in the five languages.
    if only.as_deref() == Some("b1235-closing-sheet") {
        return b1235_effects::sheets(&out);
    }
    if only.as_deref() == Some("b1235-space-sheet") {
        return b1235_play_space::sheets(&out);
    }
    if only.as_deref() == Some("b1304-where-sheet") {
        return b1304_where::sheets(&out);
    }
    if only.as_deref() == Some("b1233-vr-sheet") {
        return b1233_vr_settings::sheets(&out);
    }
    // Batch 1227 round 5: the calibration guide's card beside the held camera panel, in the motions' poses.
    if only.as_deref() == Some("b1227-guide") {
        return b1227_guide::shots(&out);
    }
    if only.as_deref() == Some("b1219-tools-overlay") {
        return orbit::b1219_tools_shots(&out);
    }
    // Batch 1227 D: the camera tools' OSC warning and the alarm that they part from VRChat's camera, in the five languages.
    if only.as_deref() == Some("b1227-no-n4n0") {
        return orbit::b1227_no_n4n0_shots(&out);
    }
    // Batch 1227 round 5: the OSC warning when another program holds VRChat's OSC port, in the five languages.
    // Batch 1227 round 7: the OSC-off line in the Quick Menu's wing, a sheet's head, the wheel and the camera tools, in the five languages.
    if only.as_deref() == Some("b1227-osc-line") {
        return orbit::b1227_osc_line_shots(&out);
    }
    if only.as_deref() == Some("b1227-osc-off") {
        return orbit::b1227_osc_off_shots(&out);
    }
    // Batch 1253: the headset's own keyboard with the page it types in, as the eyes see them.
    if only.as_deref() == Some("orbit-keyboard") {
        return orbit::keyboard::shots(&out);
    }
    if only.as_deref() == Some("b1214-clean") {
        return orbit::b1214_clean_shots(&out);
    }
    if only.as_deref() == Some("b1213-translate") {
        return orbit::b1213_footprint_shots(&out);
    }
    if only.as_deref() == Some("b1246-graphs") {
        return orbit::b1246_graphs_shots(&out);
    }
    // Batch 1215: the camera's Links button and its list, in a headset and on the desktop, in English, French and Japanese.
    if only.as_deref() == Some("b1237-qr") {
        return orbit::b1237_qr_shots(&out);
    }
    if only.as_deref() == Some("b1215-link") {
        return orbit::b1215_link_shots(&out);
    }
    // Batch 1216 [11] [12] [13]: the wing's header in a headset, Social's Collapse, the mismatch buttons' X and their place beside VRChat's camera.
    #[cfg(windows)]
    if only.as_deref() == Some("b1216-vr") {
        return orbit::b1216_vr_shots(&out);
    }
    // Batch 1217: Quit everything at the wing's outer end on either hand, the beta and activity chips after it.
    #[cfg(windows)]
    if only.as_deref() == Some("b1217-vr-menu") {
        return orbit::b1217_vr_menu_shots(&out);
    }
    // Batch 1216: the hand player's bar with N4N0's YouTube button, and the message when the world shares no video picture.
    if only.as_deref() == Some("b1216-player") {
        return orbit::b1216_player_shots(&out);
    }
    // Batch 1230: the hand player's own quality picker (closed, open for the owner and a viewer) and the still picture.
    if only.as_deref() == Some("b1230-player") {
        return orbit::b1230_player_shots(&out);
    }
    // Batch 1235: the hand player's bar (its Reposition button) and the search in its own frame, in every language.
    if only.as_deref() == Some("b1235-player") {
        return orbit::b1235_player_shots(&out);
    }
    // Batch 1202: All tools, the fused Social screen, the quick menu's row, Settings' FPS booster (made-up people only).
    if only.as_deref() == Some("b1202-overlay") {
        return orbit::b1202_overlay_shots(&out);
    }
    // Batch 1202 round 5: Social's search over the friends, the window's sections, the whole list scrolling (made-up people only).
    if only.as_deref() == Some("b1202-r5") {
        return orbit::b1202_r5_shots(&out);
    }
    // Batch 1202 round 3: the standalone menu in front of the person, at three page sizes.
    if only.as_deref() == Some("b1202-r3") {
        return orbit::b1202_r3_shots(&out);
    }
    // Batch 1205: All tools' pills floating over the page in a headset, in every language and at 100 % and 60 % (made-up people only).
    if only.as_deref() == Some("b1205") {
        return orbit::b1205_shots(&out);
    }
    // Batch 1206: the favorite lists' chooser on Instances, the status and usage pills over every page (made-up worlds and people).
    if only.as_deref() == Some("b1206-nav") {
        return orbit::b1206_nav_shots(&out);
    }
    // Batch 1210: quick video recording tiles, framing guide picker, and every guide over VRChat's camera viewfinder.
    if only.as_deref() == Some("b1210-video") {
        return orbit::b1210_video_shots(&out);
    }
    if only.as_deref() == Some("worlds-overlay") {
        return worlds_overlay::shots(&out);
    }
    if only.as_deref() == Some("b1210-overlay-input") {
        return orbit::b1210_overlay_input_shots(&out);
    }
    if only.as_deref() == Some("b1210-avatar-state") {
        return orbit::b1210_avatar_state_shots(&out);
    }
    if only.as_deref() == Some("b1210-window-review") {
        return orbit::b1210_window_review_shots(&out);
    }
    if only.as_deref() == Some("b1212-ui-overlay") {
        return orbit::b1212_ui_overlay_shots(&out);
    }
    // Batch 1213: the overlay's Settings in two columns, and its looks.
    if only.as_deref() == Some("overlay-look") {
        return overlay_look::shots(&out);
    }
    if only.as_deref() == Some("b1233-fpv-camera") {
        return orbit::b1233_fpv_camera_shots(&out);
    }
    if only.as_deref() == Some("b1332-gallery") {
        return b1332_gallery::shots(&out);
    }
    if only.as_deref() == Some("b1332-free-space") {
        return b1332_gallery::free_space_shots(&out);
    }
    if only.as_deref() == Some("b1214-fpv-overlay") {
        return orbit::b1214_fpv_overlay_shots(&out);
    }
    // Batch 1213: the wheel's Show along its top, the wheel's and the Quick Menu's Hide on their own, tiles' own colours whatever the accent.
    // Batch 1218: a video of Media playing on the overlay's sheet.
    if only.as_deref() == Some("b1218-media") {
        return orbit::b1218_media_shots(&out);
    }
    if only.as_deref() == Some("b1219-overlay") {
        return orbit::b1219_social_player_overlay_shots(&out);
    }
    if only.as_deref() == Some("b1213-tools") {
        return orbit::b1213_tools_shots(&out);
    }

    let sessions = controller::list_sessions(&settings.sessions_dir);
    let trail = sessions.first().and_then(|s| controller::session_trail(&s.dir).ok()).unwrap_or_else(spiral);

    let idle = idle_snapshot(&settings, &sessions);
    let mut recording = idle.clone();
    recording.capture.state = CaptureState::Recording;
    recording.capture.trail = trail.clone();
    recording.capture.source = Some("Spout: VRChat 1920×1080".into());
    recording.capture.session_dir = Some(settings.sessions_dir.join("Canine Test Lab 2026-10-20 02-14"));
    recording.capture.stats = Some(CaptureStats {
        frames: 4821,
        strip_ok: 4815,
        strip_failed: 6,
        keyframes: 312,
        depth_frames: 1205,
        fps: 59.8,
        decode_ms: 1.9,
        bytes: 1_840_000_000,
        elapsed_s: 82.0,
        position: trail.last().copied(),
        heading_deg: Some(135.0),
        width: 1920,
        height: 1080,
        parameter_changes: 41_870,
        mic_level: Some(0.38),
        tracking_connected: Some(true),
        tracking_devices: 6,
        tracking_samples: 44_280,
        skeleton_frames: 3_610,
        ..Default::default()
    });
    recording.capture.coverage = Some(sample_coverage(&trail));
    // Frames coming, none with the strip, as with Local User off on an upload that could not hide itself: the tile says why.
    // The two 3D pictures under way, the avatar hidden or not, and what stays on the page after the second.
    let mut picture_world = recording.clone();
    picture_world.capture.photo_3d = true;
    picture_world.capture.picture = Some(orbiters_core::settings::PictureMode::World);
    picture_world.capture.coverage = None;
    picture_world.capture.left_out = crate::state::LeftOut { wearer: orbiters_core::picture::Left::Out, others: orbiters_core::picture::Left::Out, why: None };
    let mut picture_people = picture_world.clone();
    picture_people.capture.picture = Some(orbiters_core::settings::PictureMode::People);
    picture_people.capture.left_out = Default::default();
    picture_people.capture.people = Some((5, 3));
    let cannot: &'static str = Box::leak(crate::controller::hide_self::cannot_hide_text(Some("The Tiny Astrorex"), Some("Orbiters Toolkit 0.4.11")).into_boxed_str());
    let mut picture_world_shows = picture_world.clone();
    picture_world_shows.capture.left_out = crate::state::LeftOut { wearer: orbiters_core::picture::Left::InPicture, others: orbiters_core::picture::Left::Out, why: Some(cannot.to_string()) };
    let mut idle_after = idle.clone();
    idle_after.capture.left_out = picture_world_shows.capture.left_out.clone();
    // The worn avatar in a project the fixture has, and in none: Update the Toolkit, and its polite no.
    let mut toolkit_project = idle_after.clone();
    toolkit_project.n4n0.avatar_id = Some("avtr_00000000-0000-4000-8000-000000000001".into());
    let mut toolkit_elsewhere = idle_after.clone();
    toolkit_elsewhere.n4n0.avatar_id = Some("avtr_4f3b5bc4-0000-4000-8000-000000000000".into());
    // Several VRChats on this computer (controller/vrchats.rs): one; his own beside an agent's; the agent's chosen; his
    // chosen with its camera closed.
    let vrchats = |target: u32, chosen: bool, own_camera: bool, tour: crate::state::VrchatDriverShown| {
        use crate::state::{VrchatDriverShown, VrchatRunShown};
        let mut s = idle.clone();
        let own = VrchatRunShown { pid: 37076, profile: 0, profile_known: true, account: Some("junowave".into()), world: Some("NEON HARBOR".into()), desktop: Some(true), camera: Some(own_camera), driver: VrchatDriverShown::Person, target: target == 37076, chosen: false, ..VrchatRunShown::default() };
        let tour = VrchatRunShown { pid: 8244, profile: 1, profile_known: true, account: Some("Orbiters".into()), world: Some("Paper Theater".into()), desktop: Some(true), camera: Some(!own_camera || target == 8244), driver: tour, target: target == 8244, chosen, ..VrchatRunShown::default() };
        s.vrchat.runs = vec![tour, own];
        let world = if target == 8244 { ("wrld_5a3b0001-1a2b-4c3d-8e4f-0a1b2c3d0001", "Paper Theater") } else { ("wrld_5a3b0002-1a2b-4c3d-8e4f-0a1b2c3d0002", "NEON HARBOR") };
        s.vrchat.world.world_id = Some(world.0.into());
        s.vrchat.world.world_name = Some(world.1.into());
        s
    };
    let mut vrchats_one = idle.clone();
    vrchats_one.vrchat.runs = vrchats(37076, false, true, crate::state::VrchatDriverShown::Left).vrchat.runs.into_iter().filter(|r| r.pid == 37076).collect();
    let vrchats_own = vrchats(37076, false, true, crate::state::VrchatDriverShown::Left);
    let vrchats_agent = vrchats(8244, true, false, crate::state::VrchatDriverShown::Agent { session: "p1-3f2a…".into() });
    let mut vrchats_closed = vrchats(37076, false, false, crate::state::VrchatDriverShown::Agent { session: "p1-3f2a…".into() });
    *vrchats_closed.sources = Vec::new();
    let mut no_strip = recording.clone();
    no_strip.capture.trail.clear();
    no_strip.capture.coverage = None;
    no_strip.capture.no_strip = Some(crate::state::NoStrip::MaskOff);
    no_strip.capture.stats = Some(CaptureStats {
        frames: 419,
        strip_ok: 0,
        strip_failed: 419,
        fps: 44.0,
        elapsed_s: 9.5,
        width: 1920,
        height: 1080,
        strip_missing_s: 9.5,
        ..Default::default()
    });
    let mut reconstructing = idle.clone();
    reconstructing.reconstruction = sessions.first().map(|s| crate::state::ReconstructionJob {
        session_dir: s.dir.clone(),
        stage: orbiters_core::reconstruction::Stage::Training,
        progress: 0.42,
        iteration: 3780,
        iterations: 9000,
        gaussians: 512_400,
        psnr: Some(33.2),
        seconds: 41.0,
        integrated: true,
        ..crate::state::ReconstructionJob::new(s.dir.clone(), true)
    });
    let job = reconstructing.reconstruction.clone();
    // Paused by a capture, with what it did kept: what the worker's checkpoint leaves on show. What the real worker leaves
    // is `--only pause-resume`.
    let mut paused = reconstructing.clone();
    paused.capture.state = crate::state::CaptureState::Recording;
    if let Some(j) = paused.reconstruction.as_mut() {
        j.integrated = false;
        j.floor = crate::pages::sessions::overall_progress(j);
        j.paused = true;
    }
    let waiting = |base: &Snapshot| {
        let mut s = base.clone();
        s.reconstruction = sessions.get(1).zip(job.clone()).map(|(r, j)| crate::state::ReconstructionJob { session_dir: r.dir.clone(), ..j });
        s.reconstruct_queue = sessions.iter().enumerate().filter(|(i, _)| *i != 1).map(|(_, r)| r.dir.clone()).collect();
        s
    };

    // Visited worlds: the world with the most captures has a 3D preview shared; in the one with the most pictures, the
    // first two count as shared and the next two as being sent.
    // The pictures' index is the run's own ([`sandbox_user_data`]: VRChat's own picture folder only, unless
    // `ORBITERS_SCREENSHOT_PICTURE_FOLDERS` names more); `ORBITERS_SCREENSHOT_NO_PICTURES` leaves it out altogether,
    // for scenarios that do not show pictures when VRChat's folder is a large one.
    let visited = if std::env::var_os("ORBITERS_SCREENSHOT_NO_PICTURES").is_some() { Vec::new() } else { crate::worlds::load(&settings.sessions_dir) };
    let captured = visited.iter().max_by_key(|w| (w.reconstructed(), w.sessions.len())).cloned();
    let pictured = visited.iter().max_by_key(|w| w.shots.len()).cloned();
    let signed_in = with_account(&idle, crate::state::AccountState::SignedIn { username: "Desktop Tester".into() }, None);
    let mut maps = crate::state::MapsMine::default();
    let mut sharing = signed_in.clone();
    if let Some(w) = &captured {
        maps.worlds.push(orbiters_core::maps::MineWorld {
            world_id: w.id.clone(),
            preview: Some(orbiters_core::maps::MinePreview { id: 1, splats: 600_000, created_at: None }),
            pictures: Vec::new(),
        });
    }
    if let Some(w) = &pictured {
        let first: Vec<PathBuf> = w.shots.iter().take(2).map(|s| s.path.clone()).collect();
        let hashes = crate::worlds::hashes(first.clone());
        maps.worlds.push(orbiters_core::maps::MineWorld {
            world_id: w.id.clone(),
            preview: None,
            pictures: first
                .iter()
                .filter_map(|p| hashes.get(p))
                .enumerate()
                .map(|(i, h)| orbiters_core::maps::MinePicture { id: i as u64 + 1, source_hash: h.clone() })
                .collect(),
        });
        sharing.uploads.push(crate::state::UploadStatus {
            id: 1,
            world_id: w.id.clone(),
            world_name: w.name.clone(),
            kind: crate::state::UploadKind::Pictures,
            paths: w.shots.iter().skip(2).take(2).map(|s| s.path.clone()).collect(),
            sent: 9_400_000,
            total: 21_000_000,
            state: crate::state::UploadState::Sending,
        });
    }

    // Freeing space: three reconstructed captures keeping only their 3D views, the first under way.
    let freeing = {
        let mut s = idle.clone();
        let viewed: Vec<PathBuf> = sessions.iter().filter(|x| x.reconstruction.is_some() && !x.trimmed).map(|x| x.dir.clone()).take(3).collect();
        let total: u64 = sessions.iter().filter(|x| viewed.contains(&x.dir)).map(|x| x.capture_bytes).sum();
        s.cleanup = Some(crate::state::CleanupJob {
            current: viewed.first().map(|d| (d.clone(), false)),
            trim: viewed.iter().skip(1).cloned().collect(),
            delete: Vec::new(),
            freed: total * 2 / 5,
            total,
        });
        s
    };
    let n4n0_busy = n4n0_snapshot(&signed_in);
    let n4n0_new = {
        let mut s = with_account(&idle, crate::state::AccountState::SignedOut, None);
        s.vrchat.world.avatar_name = Some("Rexouium".into());
        s.n4n0.avatar_id = Some("avtr_7f3c2b1e-0d4a-4a7b-9c55-1f0e9a2b6c11".into());
        s
    };

    // Home: N4N0's menu with what the service knows (friends to call, the light on, fast walk on, the avatar's saved
    // states).
    let home = {
        let mut s = with_calls(&n4n0_busy, false);
        s.n4n0.light = Some(crate::state::N4n0Light { on: true, color: 1, level: 0.6 });
        s.settings.walk_boost.enabled = true;
        s.n4n0.states = sample_states(s.n4n0.avatar_id.clone());
        s.n4n0.tracking = Some(orbiters_n4n0::status::TrackingView { on: true, ms: [0, 35, 78], note: "Smoothing your devices now".into() });
        s.n4n0.versions = "N4N0 1.0.9 · App 0.4.0".into();
        s.n4n0.world_video = Some(("https://www.youtube.com/watch?v=36YnV9STBqc".into(), Some("Lo-fi beats to relax to".into()), None));
        s
    };
    // The same, its N4N0's screen of version 5: a copied link can be dropped as a card.
    let home_drop = {
        let mut s = home.clone();
        s.n4n0.can_drop = true;
        s
    };
    // Batch 1129 D: VRChat looked at the avatar worn: no N4N0 on it.
    let home_no_n4n0 = {
        let mut s = home.clone();
        s.n4n0.can_drop = false;
        s.n4n0.avatar_id = Some("avtr_00000000-0000-4000-8000-000000000007".into());
        s.n4n0.avatar_read = true;
        s.n4n0.prop_sync = None;
        s
    };
    // Batch 1214: N4N0 on the avatar worn, from before the hand player: Drop works, Play is greyed and says to update N4N0.
    let home_no_player = {
        let mut s = home_drop.clone();
        s.n4n0.avatar_id = Some("avtr_00000000-0000-4000-8000-000000000008".into());
        s.n4n0.avatar_read = true;
        s.n4n0.prop_sync = Some(8);
        s.n4n0.player = false;
        s
    };
    // The same with a link card out in the world (Take back).
    let home_card = {
        let mut s = home_drop.clone();
        s.n4n0.card = Some(orbiters_n4n0::status::CardView {
            title: "1 A.M Study Session 📚 [lofi hip hop]".into(),
            link: "https://www.youtube.com/watch?v=sample00003".into(),
            left: 452,
            ..Default::default()
        });
        s
    };
    // Home as many first see it: VRChat in desktop mode (no fast walk), calls off, no light on this N4N0.
    let home_plain = {
        let mut s = idle.clone();
        s.n4n0.desktop_mode = true;
        s.settings.n4n0.wake_word = true;
        s
    };
    let home_listening = {
        let mut s = home.clone();
        s.n4n0.listening = true;
        s.n4n0.panel = Some("Fast walk is on. Say what you want, or tap a tile.".into());
        s
    };
    // Batch 1228 N3: N4N0 thinking over a sentence it heard, the window's chat bar says it.
    let home_thinking = {
        let mut s = home.clone();
        s.n4n0.thinking = true;
        s
    };

    // b1203: the VRChat account played here, not linked yet (made-up names and ids).
    let vrchat_link = |session: bool, popup: bool, accounts: Vec<crate::parts::vrchat_link::Linked>| {
        let mut s = home.clone();
        s.vrchat_link = crate::parts::vrchat_link::Status {
            read: true,
            open: true,
            max: 5,
            accounts,
            offer: Some(crate::parts::vrchat_link::Offer { vrchat_id: "usr_00000000-0000-4000-8000-0000000000a2".into(), display_name: "Nova Alt".into(), popup, ..Default::default() }),
            manual_offer: None,
            session: session.then(|| "usr_00000000-0000-4000-8000-0000000000a2".into()),
            busy: None,
            said: None,
            about: None,
            unread: None,
            friends_on_claim: false,
            sign_in: false,
        };
        s
    };
    let linked = |id: &str, name: &str, how: &str, primary: bool| crate::parts::vrchat_link::Linked { vrchat_id: id.into(), display_name: name.into(), how: how.into(), proven: how != "claimed", primary, ..Default::default() };
    let mut links_settings = with_account(&idle, crate::state::AccountState::SignedIn { username: "Desktop Tester".into() }, None);
    links_settings.vrchat_link = crate::parts::vrchat_link::Status {
        read: true,
        open: true,
        max: 5,
        accounts: vec![linked("usr_00000000-0000-4000-8000-0000000000a1", "Nova", "session", true), linked("usr_00000000-0000-4000-8000-0000000000a2", "Nova Alt", "claimed", false), linked("usr_00000000-0000-4000-8000-0000000000a3", "Nova Quest", "code", false)],
        offer: None,
        manual_offer: None,
        session: Some("usr_00000000-0000-4000-8000-0000000000a2".into()),
        busy: None,
        said: Some(crate::parts::vrchat_link::Said::Linked { name: "Nova Alt".into(), proven: false }),
        about: None,
        unread: None,
        friends_on_claim: false,
        sign_in: false,
    };
    // After Yes, the account was linked to another Orbiters account: Home says nothing of it (its report is in Settings).
    let mut link_elsewhere = vrchat_link(false, false, vec![]);
    link_elsewhere.vrchat_link.offer = None;
    link_elsewhere.vrchat_link.said = Some(crate::parts::vrchat_link::Said::Elsewhere { name: "Nova Alt".into() });
    link_elsewhere.vrchat_link.about = Some("usr_00000000-0000-4000-8000-0000000000a2".into());
    // 2026-12-16: the popup when another Orbiters account holds the link (said before Yes).
    let mut link_held = vrchat_link(false, true, vec![]);
    if let Some(o) = link_held.vrchat_link.offer.as_mut() {
        o.elsewhere = true;
    }
    let mut links_session = links_settings.clone();
    links_session.vrchat_link.accounts.truncate(1);
    links_session.vrchat_link.said = None;
    links_session.vrchat_link.manual_offer = Some(crate::parts::vrchat_link::Offer { vrchat_id: "usr_00000000-0000-4000-8000-0000000000a4".into(), display_name: "Nova Studio".into(), ..Default::default() });
    let mut scenarios = vec![
        Scenario {
            name: "home",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        // b1203 (after the first scene: later scenes start from `scenarios[0]`'s snapshot, which must stay the plain Home).
        Scenario {
            name: "home-vrchat-link",
            page: Page::Home,
            snapshot: vrchat_link(false, true, vec![]),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "home-vrchat-link-elsewhere",
            page: Page::Home,
            snapshot: link_held,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "home-vrchat-link-section",
            page: Page::Home,
            snapshot: vrchat_link(true, false, vec![linked("usr_00000000-0000-4000-8000-0000000000a1", "Nova", "session", true)]),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "settings-vrchat-links",
            page: Page::Settings,
            snapshot: links_settings.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "home-vrchat-link-report",
            page: Page::Home,
            snapshot: link_elsewhere,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "settings-vrchat-links-session",
            page: Page::Settings,
            snapshot: links_session,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            // Request15 10: the account has not N4N0 calls: Call greyed out, "Coming soon", and a press says why.
            name: "home-calls-soon",
            page: Page::Home,
            snapshot: without_calls(&home),
            frames: 90,
            open_detail: false,
            toasts: vec![(toast::Kind::Info, "Calls are coming soon to Orbiters - N4N0. They aren't open for your account yet.")],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "network-looking",
            page: Page::Home,
            snapshot: network_snapshot(&home, crate::state::LanLink::Looking),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "network-not-allowed",
            page: Page::Home,
            snapshot: network_snapshot(&home, crate::state::LanLink::NotAllowed),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "network-several",
            page: Page::Home,
            snapshot: network_snapshot(&home, crate::state::LanLink::Choose),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "network-connected",
            page: Page::Home,
            snapshot: network_snapshot(&home, crate::state::LanLink::Connected),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "network-settings",
            page: Page::Settings,
            snapshot: network_snapshot(&home, crate::state::LanLink::Connected),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "home-listening",
            page: Page::Home,
            snapshot: home_listening,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: Some(pos2(560.0, 300.0)),
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "home-thinking",
            page: Page::Home,
            snapshot: home_thinking,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "home-youtube",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Search, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-results",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Results, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-results-scrolled",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 560.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Results, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-call",
            page: Page::Home,
            // The account has N4N0 calls: the page of friends to call.
            snapshot: with_calls(&home, false),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Call, samples: true }),
            library: None,
        },
        Scenario {
            // N4N0-11: the wake word heard during a call puts "Talk with N4N0?" up, half its time gone.
            name: "wake-offer",
            page: Page::Home,
            snapshot: with_wake_offer(&with_calls(&home, false)),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            // REQUEST14 stage 1: a friend here offers to look at a 3D picture together (Show, the cross for Not now).
            name: "shared-view-offer",
            page: Page::Home,
            snapshot: with_share_offer(&home),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            // Both up: the offer stands over "Talk with N4N0?".
            name: "shared-view-offer-with-talk",
            page: Page::Home,
            snapshot: with_share_offer(&with_wake_offer(&with_calls(&home, false))),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "home-ringing",
            page: Page::Home,
            snapshot: with_calls(&home, true),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "home-photo",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Photo, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-music",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Music, samples: true }),
            library: None,
        },
        // A browser plays a YouTube video (found there): Home's music card copies its link, the music page offers Drop.
        Scenario {
            name: "home-playing-youtube",
            page: Page::Home,
            snapshot: home_drop.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Home, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-music-youtube",
            page: Page::Home,
            snapshot: home_drop.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Music, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-light",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Light, samples: true }),
            library: None,
        },
        Scenario {
            name: "update-ready",
            page: Page::Home,
            snapshot: {
                let mut s = home.clone();
                s.settings.development = true;
                s.update.enabled = true;
                s.update.state = crate::state::UpdateState::Ready { version: "0.3.2-dev.2".into(), notes: "Development build 0.3.2-dev.2".into(), older: false, blocked: false };
                s
            },
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 200.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "home-qr",
            page: Page::Home,
            snapshot: {
                let mut s = home.clone();
                s.n4n0.qr = crate::overlay::menu_pages::sample_qr();
                s
            },
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Qr, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-instances",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::AddFriend, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-qr-no-camera",
            page: Page::Home,
            snapshot: {
                let mut s = home.clone();
                s.n4n0.qr = orbiters_n4n0_core::qr::QrView {
                    phase: orbiters_n4n0_core::qr::QrPhase::NoCamera,
                    note: orbiters_n4n0_core::qr::no_camera_note(Some(false)),
                    ..Default::default()
                };
                s
            },
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Qr, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-tracking",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Tracking, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-suggest",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Suggest, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-feedback-idea",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Suggest, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-feedback-private",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Suggest, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-feedback-problem",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Suggest, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-feedback-lines",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 1200.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Suggest, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-feedback-signed-out",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Suggest, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-feedback-unreached",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Suggest, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-feedback-sent",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Suggest, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-answered",
            page: Page::Home,
            snapshot: Snapshot { feedback: orbiters_core::feedback::mine::Waiting { unread: 1, latest: 914 }, ..home.clone() },
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Home, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-feedback-mine",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 1200.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Suggest, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-feedback-talk",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Suggest, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-feedback-talk-end",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 1200.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Suggest, samples: true }),
            library: None,
        },
        // Batch 1129 D, 1214: the avatar worn is known to have no N4N0: Play on hand player greyed and Drop hidden; Play pointed at, why and the way to add it.
        Scenario { name: "home-results-drop-no-n4n0", page: Page::Home, snapshot: home_no_n4n0.clone(), frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: Some(HomeShot { page: MenuPage::Results, samples: true }), library: None },
        Scenario { name: "home-results-drop-no-n4n0-hover", page: Page::Home, snapshot: home_no_n4n0.clone(), frames: 90, open_detail: false, toasts: vec![], pointer: Some(pos2(1050.0, 473.0)), scroll: 0.0, world: None, home: Some(HomeShot { page: MenuPage::Results, samples: true }), library: None },
        Scenario { name: "home-results-play-no-n4n0-tooltip", page: Page::Home, snapshot: home_no_n4n0.clone(), frames: 90, open_detail: false, toasts: vec![], pointer: Some(pos2(1050.0, 355.0)), scroll: 0.0, world: None, home: Some(HomeShot { page: MenuPage::Results, samples: true }), library: None },
        Scenario { name: "home-results-play-no-player-tooltip", page: Page::Home, snapshot: home_no_player.clone(), frames: 90, open_detail: false, toasts: vec![], pointer: Some(pos2(1050.0, 355.0)), scroll: 0.0, world: None, home: Some(HomeShot { page: MenuPage::Results, samples: true }), library: None },
        Scenario {
            name: "home-results-drop",
            page: Page::Home,
            snapshot: home_drop.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Results, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-states",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::States, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-states-avatar",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::States, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-states-other",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::States, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-photo-camera",
            page: Page::Home,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Photo, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-music-card",
            page: Page::Home,
            snapshot: home_card.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Music, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-results-card",
            page: Page::Home,
            snapshot: home_card.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Results, samples: true }),
            library: None,
        },
        Scenario {
            name: "home-plain-states",
            page: Page::Home,
            snapshot: home_plain.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::States, samples: false }),
            library: None,
        },
        Scenario {
            name: "home-plain",
            page: Page::Home,
            snapshot: home_plain.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "home-plain-youtube",
            page: Page::Home,
            snapshot: home_plain.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Search, samples: false }),
            library: None,
        },
        Scenario {
            name: "home-plain-call",
            page: Page::Home,
            snapshot: home_plain.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Call, samples: false }),
            library: None,
        },
        Scenario {
            name: "home-plain-light",
            page: Page::Home,
            snapshot: home_plain.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Light, samples: false }),
            library: None,
        },
        #[cfg(target_os = "macos")]
        Scenario {
            name: "mac-calls-account",
            page: Page::Settings,
            snapshot: {
                let mut s = n4n0_busy.clone();
                s.settings.n4n0.calls = true;
                s.n4n0.calls.link = crate::state::CallLink::NoAccount;
                s
            },
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "n4n0-calls",
            page: Page::Social,
            snapshot: with_calls(&n4n0_busy, true),
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 1060.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            // Request15 10: the same section for an account without N4N0 calls: "Coming soon", nothing to start.
            name: "n4n0-calls-soon",
            page: Page::Social,
            snapshot: without_calls(&n4n0_busy),
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 1900.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "n4n0",
            page: Page::Social,
            snapshot: n4n0_busy.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        // Batch 1130 K: the friend alerts N4N0 keeps, listed with their Stop; one of them about another VRChat account.
        Scenario {
            name: "n4n0-friend-alerts",
            page: Page::Social,
            snapshot: with_friend_alerts(&n4n0_busy),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 940.0,
            world: None,
            home: None,
            library: None,
        },
        // On your avatar: the panel, the menu, the AFK message, Keep my pose and Controller input (an avatar using four).
        Scenario {
            name: "n4n0-avatar",
            page: Page::Social,
            snapshot: {
                let mut s = n4n0_busy.clone();
                s.n4n0.input_params = 4;
                s
            },
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 560.0,
            world: None,
            home: None,
            library: None,
        },
        // Show N4N0 off (REQUEST15 item 3): the bot hidden, its menu still on the avatar's screen; then an avatar whose
        // older N4N0 hides its screen with the bot, so the menu goes to the overlay meanwhile.
        Scenario {
            name: "n4n0-bot-hidden",
            page: Page::Social,
            snapshot: {
                let mut s = n4n0_busy.clone();
                s.n4n0.screen = true;
                s.n4n0.bot = Some(false);
                s.n4n0.bot_keeps_menu = true;
                s
            },
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 560.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "n4n0-bot-older-screen",
            page: Page::Social,
            snapshot: {
                let mut s = n4n0_busy.clone();
                s.n4n0.screen = true;
                s.n4n0.bot = Some(false);
                s.n4n0.bot_keeps_menu = false;
                s
            },
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 560.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "n4n0-testing",
            page: Page::Social,
            snapshot: {
                let mut s = n4n0_busy.clone();
                s.n4n0.test_face = Some(crate::state::N4n0Face::Happy);
                s.n4n0.test_afk = true;
                s
            },
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 100_000.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "n4n0-scrolled",
            page: Page::Social,
            snapshot: n4n0_busy.clone(),
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 760.0,
            world: None,
            home: None,
            library: None,
        },
        // Batch 1201 C round 8: the notification sounds' card (the boop's switch off, the volume lowered).
        Scenario {
            name: "settings-sounds-c8",
            page: Page::Settings,
            snapshot: {
                let mut s = n4n0_busy.clone();
                s.settings.sounds.boop = false;
                s.settings.sounds.volume = 0.6;
                s
            },
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        // Batch 1201 C round 5: the Footprint card with the graphics card and the whole computer (made-up figures; the voice worker holding its models).
        Scenario {
            name: "n4n0-footprint-c5",
            page: Page::Settings,
            snapshot: footprint_c5(&n4n0_busy),
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        // N4N0's menu settings: its keyboard and look.
        Scenario {
            name: "n4n0-menu-settings",
            page: Page::Social,
            snapshot: n4n0_busy,
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 1180.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "n4n0-new",
            page: Page::Social,
            snapshot: n4n0_new,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "capture-idle",
            page: Page::Sessions,
            snapshot: idle.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "capture-recording",
            page: Page::Sessions,
            snapshot: recording,
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "capture-picture-people",
            page: Page::Sessions,
            snapshot: picture_people,
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "capture-picture-world",
            page: Page::Sessions,
            snapshot: picture_world,
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "capture-picture-world-shows",
            page: Page::Sessions,
            snapshot: picture_world_shows,
            frames: 120,
            open_detail: false,
            toasts: vec![(toast::Kind::Info, cannot)],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "capture-toolkit-project",
            page: Page::Sessions,
            snapshot: toolkit_project,
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "capture-toolkit-elsewhere",
            page: Page::Sessions,
            snapshot: toolkit_elsewhere,
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "capture-idle-after",
            page: Page::Sessions,
            snapshot: idle_after,
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "capture-no-strip",
            page: Page::Sessions,
            snapshot: no_strip,
            frames: 120,
            open_detail: false,
            toasts: vec![(toast::Kind::Warning, crate::state::NoStrip::MaskOff.message())],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "capture-vrchats-one",
            page: Page::Sessions,
            snapshot: vrchats_one,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "capture-vrchats-own",
            page: Page::Sessions,
            snapshot: vrchats_own,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "capture-vrchats-agent",
            page: Page::Sessions,
            snapshot: vrchats_agent,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "capture-vrchats-closed",
            page: Page::Sessions,
            snapshot: vrchats_closed,
            frames: 90,
            open_detail: false,
            toasts: vec![(toast::Kind::Error, Box::leak(orbiters_i18n::tr!("Open the camera in {who}'s VRChat first", who = "junowave").into_boxed_str()))],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "toasts",
            page: Page::Sessions,
            snapshot: idle.clone(),
            frames: 60,
            open_detail: false,
            toasts: vec![
                (toast::Kind::Success, "Session saved: 4,821 frames, 312 keyframes, 1,205 depth frames."),
                (toast::Kind::Info, "New world: started a new session."),
            ],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "sessions",
            page: Page::Sessions,
            snapshot: idle.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: Some(pos2(400.0, 300.0)),
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "session-detail",
            page: Page::Sessions,
            snapshot: idle.clone(),
            frames: 150,
            open_detail: true,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "sessions-waiting",
            page: Page::Sessions,
            snapshot: waiting(&idle),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "session-waiting",
            page: Page::Sessions,
            snapshot: waiting(&idle),
            frames: 150,
            open_detail: true,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "session-reconstruction-paused",
            page: Page::Sessions,
            snapshot: paused,
            frames: 150,
            open_detail: true,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "session-reconstructing",
            page: Page::Sessions,
            snapshot: reconstructing,
            frames: 150,
            open_detail: true,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "settings-booster",
            page: Page::Settings,
            // The figures are sample data for the picture, not measured.
            snapshot: {
                use orbiters_booster::{engine, trial};
                let mut s = idle.clone();
                s.steamvr.running = true;
                s.settings.booster.level = orbiters_booster::Level::Background;
                s.booster.watching = true;
                s.booster.overlay.streamer = true;
                let report = &mut s.booster.overlay.report;
                report.line = engine::Line::Kept;
                report.limit = orbiters_booster::classify::Limit::Processor;
                report.comparisons = vec![trial::Comparison {
                    kind: trial::Kind::Programs,
                    verdict: trial::Verdict::Kept,
                    before_fps: 36.0,
                    after_fps: 41.0,
                    before_filled: 0.49,
                    after_filled: 0.38,
                    before_over_2x: 0.0,
                    after_over_2x: 0.0,
                    before_late_cpu: 0.4,
                    after_late_cpu: 0.3,
                    before_late_gpu: 0.0,
                    after_late_gpu: 0.0,
                    stalls_at_switch: 0,
                    kept: true,
                }];
                s
            },
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "settings-translate",
            page: Page::Settings,
            // Live translation on, with an AI app found on this computer. Sample figures, not measured.
            snapshot: {
                let mut s = idle.clone();
                s.steamvr.running = true;
                s.settings.translate.enabled = true;
                s.translate.set(crate::state::TranslateStatus {
                    state: crate::state::TranslateState::Looking,
                    shown: 3,
                    lines: 5,
                    look_ms: Some(214),
                    server: Some("http://127.0.0.1:1234/v1".into()),
                    models: vec!["qwen3.5-2b".into(), "qwen3-8b".into(), "translategemma-4b-it".into()],
                    waited_s: None,
                    // The advice a too small model gets.
                    small_model: Some("qwen3.5-2b".into()),
                    // Which way translations follow the world (batch 1130 M round 11).
                    world: crate::state::WorldFollow::Eyes,
                    recording_s: None,
                    ..Default::default()
                });
                s
            },
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "settings-translate-loading",
            page: Page::Settings,
            // Batch 1203: the built-in translator's model loading, the screen read meanwhile. Sample figures.
            snapshot: {
                let mut s = idle.clone();
                s.steamvr.running = true;
                s.settings.translate.enabled = true;
                s.translate.set(crate::state::TranslateStatus { state: crate::state::TranslateState::LoadingTranslator, state_s: 2, looks: 1, model: Some(crate::state::TranslateModel { role: "overlay".into(), before_mb: Some(212.0), held: crate::state::ModelHeld::Loading }), ..Default::default() });
                *s.n4n0.resources = vec![crate::state::ProcessUsage { name: "SteamVR overlay".into(), role: "overlay".into(), memory_mb: 690.0, cpu_percent: 160.0, part: true, gpu_percent: Some(3.0), ..Default::default() }];
                s
            },
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "settings-translate-model",
            page: Page::Settings,
            // Batch 1203: on and translating with the built-in model, its memory and shares measured. Sample figures.
            snapshot: {
                let mut s = idle.clone();
                s.steamvr.running = true;
                s.settings.translate.enabled = true;
                s.translate.set(crate::state::TranslateStatus { state: crate::state::TranslateState::Translating(2), shown: 3, lines: 5, looks: 12, first_line: Some("Bienvenue au club".into()), model: Some(crate::state::TranslateModel { role: "overlay".into(), before_mb: Some(212.0), held: crate::state::ModelHeld::InMemory }), ..Default::default() });
                *s.n4n0.resources = vec![crate::state::ProcessUsage { name: "SteamVR overlay".into(), role: "overlay".into(), memory_mb: 1174.0, cpu_percent: 96.0, part: true, gpu_percent: Some(3.0), ..Default::default() }];
                s
            },
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "settings-translate-stopped",
            page: Page::Settings,
            // Batch 1203: turned off, the model let go and its memory back to the system. Sample figures.
            snapshot: {
                let mut s = idle.clone();
                s.steamvr.running = true;
                s.settings.translate.enabled = true;
                s.settings.translate.enabled = false;
                s.translate.set(crate::state::TranslateStatus { model: Some(crate::state::TranslateModel { role: "overlay".into(), before_mb: Some(212.0), held: crate::state::ModelHeld::Released }), ..Default::default() });
                *s.n4n0.resources = vec![crate::state::ProcessUsage { name: "SteamVR overlay".into(), role: "overlay".into(), memory_mb: 224.0, cpu_percent: 1.0, part: true, gpu_percent: Some(3.0), ..Default::default() }];
                s
            },
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "settings-perf-report",
            page: Page::Settings,
            // N-friend-lag: a Performance report made and shown before sending, and the self-check's hint. Sample lines.
            snapshot: {
                let mut s = idle.clone();
                let sample = serde_json::json!({
                    "machine": { "cpu": "Intel(R) Core(TM) i5-7400 CPU @ 3.00GHz", "physical_cores": 4, "logical_processors": 4, "core_kinds": [], "gpus": [{"name": "NVIDIA GeForce GTX 1060 6GB", "dedicated_mb": 6144.0, "driver": "32.0.15.6094"}], "ram_total_mb": 16384.0, "ram_free_mb": 3900.0, "displays": [{"width": 1920, "height": 1080, "hz": 60}] },
                    "windows": { "os": "Windows 10 Home 10.0.19045", "antivirus": ["Windows Defender"] },
                    "steamvr": { "drivers": ["orbiters_smooth"] }, "programs_running": ["OVR Toolkit", "Discord"], "features": ["steamvr_overlay", "panels_wheel", "panels_quick_menu", "watch"],
                    "hint": "reconstruct_gpu", "lines": [],
                });
                s.perf.set(crate::perf::PerfView {
                    hint: Some(crate::perf::Hint { key: "reconstruct_gpu".into(), part: None }),
                    report: Some(crate::perf::ReportView { path: Some("perf-report-20261116044800.json".into()), summary: crate::perf::report::summary(&sample), ..Default::default() }),
                });
                s
            },
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 1250.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "settings-translate-orbiters",
            page: Page::Settings,
            // Orbiters chosen, its notice not yet accepted.
            snapshot: {
                let mut s = idle.clone();
                s.steamvr.running = true;
                s.settings.translate.enabled = true;
                s.settings.translate.provider = orbiters_core::settings::TranslateProvider::Orbiters;
                s.translate.set(crate::state::TranslateStatus { state: crate::state::TranslateState::NeedsAgreement, ..Default::default() });
                s
            },
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        // What N4N0 says about what it sends by itself (`pages/consent.rs`), each over Home.
        Scenario {
            name: "consent-start",
            page: Page::Home,
            snapshot: { let mut s = idle.clone(); (s.settings.usage, s.settings.diagnostics) = Default::default(); s },
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "consent-start-open",
            page: Page::Home,
            snapshot: { let mut s = idle.clone(); (s.settings.usage, s.settings.diagnostics) = Default::default(); s },
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "consent-start-refused",
            page: Page::Home,
            snapshot: { let mut s = idle.clone(); (s.settings.usage, s.settings.diagnostics) = Default::default(); s },
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "consent-world",
            page: Page::Home,
            snapshot: { let mut s = idle.clone(); (s.settings.consent.world_told, s.private_captures) = (false, true); s },
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        // Settings › Privacy: the diagnostics reports' switch (settings_r21 brings it into view).
        Scenario {
            name: "settings-diagnostics",
            page: Page::Settings,
            snapshot: idle.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        // REQUEST13: Explorer points under the Orbiters account (12.5 points, Explorer, 37.5 to Navigator), and the switch.
        Scenario {
            name: "settings-explorer",
            page: Page::Settings,
            snapshot: with_explorer_points(&signed_in, 12.5),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        // Below zero after a picture was removed: no title, the way to Explorer.
        Scenario {
            name: "settings-explorer-negative",
            page: Page::Settings,
            snapshot: with_explorer_points(&signed_in, -1.0),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        // The three cards of the corner at once: "Talk with N4N0?", a friend's shared view, the world notice, 12 apart.
        Scenario {
            name: "world-notice-stacked",
            page: Page::Home,
            snapshot: with_world_notice(&with_share_offer(&with_wake_offer(&with_calls(&idle, false)))),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        // Batch 1129 D: the avatar worn has no capture kit: the card offers the person's own N4N0 avatar worn last; the demo avatar
        // (pointed at: why it is offered); while VRChat switches; when it did not.
        Scenario { name: "world-notice-switch", page: Page::Home, snapshot: with_world_notice_switch(&idle, Some("Moss Golem"), controller::notice_switch::SwitchState::Offered), frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None },
        Scenario { name: "world-notice-switch-demo-hover", page: Page::Home, snapshot: with_world_notice_switch(&idle, None, controller::notice_switch::SwitchState::Offered), frames: 90, open_detail: false, toasts: vec![], pointer: Some(pos2(1000.0, 779.0)), scroll: 0.0, world: None, home: None, library: None },
        Scenario { name: "world-notice-switching", page: Page::Home, snapshot: with_world_notice_switch(&idle, Some("Moss Golem"), controller::notice_switch::SwitchState::Switching), frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None },
        Scenario { name: "world-notice-switch-failed-hover", page: Page::Home, snapshot: with_world_notice_switch(&idle, None, controller::notice_switch::SwitchState::Failed { signed_in: false }), frames: 90, open_detail: false, toasts: vec![], pointer: Some(pos2(990.0, 779.0)), scroll: 0.0, world: None, home: None, library: None },
        // REQUEST13: arriving in a world with no public 3D picture yet: the window's card.
        Scenario {
            name: "world-notice",
            page: Page::Home,
            snapshot: with_world_notice(&idle),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "settings",
            page: Page::Settings,
            snapshot: idle.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        // The Orbiters account: signed out, then finishing in the browser.
        Scenario {
            name: "settings-signed-out",
            page: Page::Settings,
            snapshot: with_account(&idle, crate::state::AccountState::SignedOut, None),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "settings-signing-in",
            page: Page::Settings,
            snapshot: with_account(&idle, crate::state::AccountState::SigningIn, None),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        // Content under the title bar (and the sessions under their heading): blurred, not cut.
        Scenario {
            name: "capture-scrolled",
            page: Page::Sessions,
            snapshot: idle.clone(),
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 112.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "settings-walk",
            page: Page::Settings,
            snapshot: {
                let mut s = idle.clone();
                s.settings.walk_boost.enabled = true;
                s.steamvr.walk_path = Some(crate::state::WalkPath::PlaySpace(crate::state::WhyPlaySpace::OldDriver));
                s.settings.world_performance = true;
                s
            },
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 3450.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "settings-walk-trackers",
            page: Page::Settings,
            snapshot: {
                let mut s = idle.clone();
                s.settings.walk_boost.enabled = true;
                s.steamvr.walk_path = Some(crate::state::WalkPath::PlaySpace(crate::state::WhyPlaySpace::OtherTrackingSystem));
                s.settings.world_performance = true;
                s
            },
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 5600.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "settings-scrolled",
            page: Page::Settings,
            snapshot: idle.clone(),
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 250.0,
            world: None,
            home: None,
            library: None,
        },
        // The end of Settings: starting with Windows and SteamVR (SteamVR to be told at its next start), interface, about.
        Scenario {
            name: "settings-start",
            page: Page::Settings,
            snapshot: {
                let mut s = idle.clone();
                s.settings.startup.steamvr = true;
                s.settings.startup.steamvr_pending = true;
                s
            },
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 100_000.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "worlds",
            page: Page::History,
            snapshot: signed_in.clone(),
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: Some(pos2(420.0, 260.0)),
            scroll: 0.0,
            world: Some(WorldShot { maps: Some(maps.clone()), ..Default::default() }),
            home: None,
            library: None,
        },
        // The world's page flying back into its card (closed on frame 120; `--extend`/`--sequence` show it land).
        Scenario {
            name: "world-close",
            page: Page::History,
            snapshot: signed_in.clone(),
            frames: 140,
            open_detail: true,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: Some(WorldShot { maps: Some(maps.clone()), ..Default::default() }),
            home: None,
            library: None,
        },
        // A picture shown large shrinking back into its tile (closed on frame 170).
        Scenario {
            name: "world-viewer-close",
            page: Page::History,
            snapshot: signed_in.clone(),
            frames: 200,
            open_detail: true,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: Some(WorldShot { pictures: true, view: Some(1), maps: Some(maps.clone()), ..Default::default() }),
            home: None,
            library: None,
        },
        // The card flying into the world's page, a sixth of a second in.
        Scenario {
            name: "world-flight",
            page: Page::History,
            snapshot: signed_in.clone(),
            frames: 56,
            open_detail: true,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: Some(WorldShot { maps: Some(maps.clone()), ..Default::default() }),
            home: None,
            library: None,
        },
        Scenario {
            name: "world-detail",
            page: Page::History,
            snapshot: signed_in.clone(),
            frames: 170,
            open_detail: true,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: Some(WorldShot { maps: Some(maps.clone()), ..Default::default() }),
            home: None,
            library: None,
        },
        // Batch 1202 round 2: VRC Search's part of a world's page, with worlds like it (invented answers).
        Scenario {
            name: "world-vrc-search",
            page: Page::History,
            snapshot: signed_in.clone(),
            frames: 170,
            open_detail: true,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: Some(WorldShot { maps: Some(maps.clone()), ..Default::default() }),
            home: None,
            library: None,
        },
        Scenario {
            name: "world-waiting",
            page: Page::History,
            snapshot: waiting(&signed_in),
            frames: 170,
            open_detail: true,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: Some(WorldShot { maps: Some(maps.clone()), ..Default::default() }),
            home: None,
            library: None,
        },
        Scenario {
            name: "world-pictures",
            page: Page::History,
            snapshot: signed_in.clone(),
            frames: 200,
            open_detail: true,
            toasts: vec![],
            pointer: None,
            scroll: 560.0,
            world: Some(WorldShot { pictures: true, select: 3, maps: Some(maps.clone()), ..Default::default() }),
            home: None,
            library: None,
        },
        Scenario {
            name: "world-sharing",
            page: Page::History,
            snapshot: sharing,
            frames: 200,
            open_detail: true,
            toasts: vec![],
            pointer: None,
            scroll: 560.0,
            world: Some(WorldShot { pictures: true, maps: Some(maps.clone()), ..Default::default() }),
            home: None,
            library: None,
        },
        Scenario {
            name: "world-signed-out",
            page: Page::History,
            snapshot: with_account(&idle, crate::state::AccountState::SignedOut, None),
            frames: 200,
            open_detail: true,
            toasts: vec![],
            pointer: None,
            scroll: 560.0,
            world: Some(WorldShot { pictures: true, select: 2, ..Default::default() }),
            home: None,
            library: None,
        },
        Scenario {
            name: "world-viewer",
            page: Page::History,
            snapshot: signed_in.clone(),
            frames: 200,
            open_detail: true,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: Some(WorldShot { pictures: true, view: Some(1), maps: Some(maps), ..Default::default() }),
            home: None,
            library: None,
        },
        Scenario {
            name: "sessions-storage",
            page: Page::Sessions,
            snapshot: idle.clone(),
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: Some(LibraryShot::Storage { confirming: false }),
        },
        Scenario {
            name: "sessions-storage-confirm",
            page: Page::Sessions,
            snapshot: idle.clone(),
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: Some(LibraryShot::Storage { confirming: true }),
        },
        // The service deleting: how far it got, in the popover and on the cards.
        Scenario {
            name: "sessions-freeing",
            page: Page::Sessions,
            snapshot: freeing,
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: Some(LibraryShot::Storage { confirming: false }),
        },
        Scenario {
            name: "session-trim",
            page: Page::Sessions,
            snapshot: idle.clone(),
            frames: 150,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: Some(LibraryShot::Trim { asking: false }),
        },
        Scenario {
            name: "session-trim-asking",
            page: Page::Sessions,
            snapshot: idle.clone(),
            frames: 180,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: Some(LibraryShot::Trim { asking: true }),
        },
        Scenario {
            name: "session-view-only",
            page: Page::Sessions,
            snapshot: idle.clone(),
            frames: 150,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: Some(LibraryShot::ViewOnly),
        },
        // The videos the worlds played ([`stage_history`], History on its Videos filter): by day, a bookmark list, the bookmark picker.
        Scenario {
            name: "videos",
            page: Page::History,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "videos-scrolled",
            page: Page::History,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 260.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "videos-list",
            page: Page::History,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "videos-picker",
            page: Page::History,
            snapshot: home.clone(),
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        },
        Scenario {
            name: "sessions-scrolled",
            page: Page::Sessions,
            snapshot: idle,
            frames: 120,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 140.0,
            world: None,
            home: None,
            library: None,
        },
    ];

    // Unity projects and Capture's N4N0 card: every state, the dialogs, and frames in the middle of their motion
    // (`-mid`: a few frames after the press that starts it). The panel docks on the default window; `--width 1040`
    // shows the narrow layout (`projects-narrow-detail`, `projects-sheet-*`).
    for name in [
        "projects-gallery",
        "projects-detail",
        "projects-packages",
        "projects-narrow-detail",
        "projects-loading",
        "projects-scanning",
        "projects-empty",
        "projects-panel-loading",
        "projects-error",
        "projects-opening-missing",
        "projects-opening-elsewhere",
        "projects-opening-installing",
        "projects-opening-licence",
        "projects-opening-room",
        "projects-opening-failed",
        "projects-opening-scrolled",
        #[cfg(target_os = "macos")]
        "projects-opening-rosetta",
        "projects-unity-stuck",
        "projects-unity-waiting",
        "projects-asset-update",
        "projects-asset-update-old",
        "projects-asset-updating",
        "projects-asset-updating-lost",
        "projects-asset-updating-working",
        "projects-asset-updating-reached",
        "projects-n4n0-on",
        "projects-packages-check",
        "projects-busy",
        "projects-search",
        "projects-proposals",
        "projects-repos",
        "projects-repos-loading",
        "projects-repos-mid",
        "projects-repos-cards",
        "projects-repos-scrolled",
        "projects-repos-search",
        "projects-repos-search-japanese",
        "projects-repos-search-owner",
        "projects-repos-nothing",
        "projects-repos-many",
        "projects-repos-added",
        "projects-repos-unreachable",
        "projects-repos-partly",
        "projects-repos-bare",
        "projects-panel-cut",
        "projects-panel-cut-top",
        "projects-new",
        "projects-new-custom",
        "projects-new-duplicate",
        "projects-new-copying",
        "projects-new-mid",
        "projects-new-open",
        "projects-installing",
        "projects-setup",
        "projects-setup-closed",
        "projects-setup-done",
        "projects-setup-several",
        "projects-setup-several-some",
        "projects-setup-declined",
        "projects-setup-failed",
        "projects-installed",
        "projects-setup-from-panel",
        "projects-sheet-mid",
        "projects-sheet-open",
        "projects-switch-mid",
        "projects-press",
        "projects-hover",
        "projects-dropdown",
        "projects-menu",
        "projects-avatars",
        "projects-avatars-loading",
        "projects-avatars-empty",
        "projects-avatars-mid",
        "projects-avatars-open",
        "projects-choice",
        "projects-add-n4n0-worn",
        "projects-add-n4n0-pick",
        "projects-ready",
        "projects-capture",
        "projects-crossfade",
        "projects-resize",
        "projects-resize-mid",
        "projects-mixer",
        "projects-mixer-installed",
        "projects-mixer-adding",
        "projects-mixer-open-mid",
        "projects-mixer-open",
        "projects-mixer-fold-mid",
        "projects-new-covers",
        "projects-new-novcc",
        "projects-new-loading",
        "projects-repos-novcc",
        "projects-icons-live",
        "projects-repos-crossfade",
        "projects-repos-live",
        "projects-commits",
        "projects-commits-mid",
        "projects-commits-open",
        "projects-commits-narrow",
        "projects-world",
    ] {
        let capture = name.starts_with("projects-avatars") || matches!(name, "projects-choice" | "projects-ready" | "projects-capture");
        let mut snapshot = scenarios[0].snapshot.clone();
        snapshot.n4n0.avatar_id = Some("avtr_00000000-0000-4000-8000-000000000000".into());
        snapshot.n4n0.manifest = name == "projects-ready";
        snapshot.n4n0.prop_sync = (name == "projects-ready").then_some(8);
        // The development gallery, which has N4N0.
        snapshot.account.development = true;
        scenarios.push(Scenario {
            name,
            page: if capture { Page::Sessions } else { Page::Projects },
            snapshot,
            frames: if matches!(name, "projects-icons-live" | "projects-repos-live") {
                // Real lookups: time for them to land.
                600
            } else if name == "projects-resize-mid" {
                60
            } else if name == "projects-commits-mid" {
                // The rows coming in one after the other.
                12
            } else if matches!(name, "projects-crossfade" | "projects-new-loading" | "projects-repos-crossfade") {
                66
            } else if name.ends_with("-mid") {
                67
            } else if name.ends_with("-open") || matches!(name, "projects-dropdown" | "projects-menu" | "projects-setup-from-panel") {
                100
            } else {
                90
            },
            open_detail: false,
            toasts: vec![],
            // The wheel over the panel, not the cards beside it.
            pointer: matches!(name, "projects-panel-cut-top" | "projects-opening-scrolled").then_some(pos2(1050.0, 500.0)),
            scroll: match name {
                "projects-proposals" => 560.0,
                "projects-repos-scrolled" => 5000.0,
                "projects-repos-added" => 520.0,
                "projects-panel-cut-top" => 110.0,
                "projects-opening-scrolled" => 900.0,
                _ => 0.0,
            },
            world: None,
            home: None,
            library: None,
        });
    }
    // The selected project's 3D preview (a stand-in scene, or `ORBITERS_PREVIEW_FILE`, one Toolkit wrote): settled,
    // rising out of the ground, the camera swinging round, turned by a drag, its window growing out of the card and
    // open (with two scenes), close up and from behind in the open window (materials' look), in the scene's light and
    // switched to the studio's, a sheet's on narrow windows (`--width 1040`), and the notes of projects without one.
    for (name, frames) in [
        ("projects-preview", 200),
        ("projects-preview-reveal", 30),
        ("projects-preview-swing", 60),
        ("projects-preview-turned", 120),
        ("projects-preview-open-mid", 96),
        ("projects-preview-open", 230),
        ("projects-preview-close", 230),
        ("projects-preview-back", 230),
        ("projects-preview-scene-light", 230),
        ("projects-preview-studio-light", 230),
        ("projects-preview-scenes", 230),
        ("projects-preview-sheet", 200),
        ("projects-preview-none", 90),
        ("projects-preview-no-toolkit", 90),
        ("projects-preview-old-toolkit", 90),
        ("projects-preview-building", 90),
        ("projects-preview-no-scene", 90),
        ("projects-preview-native", 200),
        ("projects-preview-native-building", 90),
        ("projects-preview-native-open", 230),
        ("projects-preview-native-switch", 200),
        ("projects-preview-native-switched", 300),
        ("projects-preview-native-all", 200),
        ("projects-stills", 120),
    ] {
        let mut snapshot = scenarios[0].snapshot.clone();
        snapshot.account.development = true;
        scenarios.push(Scenario {
            name,
            page: Page::Projects,
            snapshot,
            frames,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }

    for name in [
        "gallery-mixed",
        "gallery-server-only",
        "gallery-unlisted-world",
        "gallery-mine",
        "gallery-shared",
        "gallery-3d",
        "gallery-3d-empty",
        "gallery-search",
        "gallery-owner",
        "gallery-public",
        "gallery-grantee",
        "gallery-friends",
        "gallery-friends-error",
        "gallery-friends-search",
        "gallery-friends-there",
        "gallery-window-menu",
        "gallery-window-copied",
        "gallery-explicit",
        "gallery-error",
        "gallery-picture",
        "gallery-progress",
        "gallery-request",
        "gallery-instance",
        "gallery-instance-live",
        "gallery-instance-closed",
        "gallery-instance-error",
        "gallery-empty",
        "gallery-requests",
        "gallery-requests-explicit",
        "gallery-requests-approved",
        "gallery-requests-error",
        "gallery-requests-outgoing",
        "gallery-requests-denied",
        "gallery-requests-empty",
        "gallery-requests-opening",
        "gallery-requests-close",
        "gallery-instance-close",
        "gallery-done",
        "gallery-open",
        "gallery-open-mid",
        "gallery-close-mid",
        "gallery-next",
        "gallery-next-mid",
        "gallery-select",
        "gallery-select-mid",
        "gallery-drag-lift",
        "gallery-copied",
        "gallery-copy-link",
        "gallery-copy-link-offer",
        "gallery-edited",
        "gallery-updating",
        "gallery-update-replacing",
        "gallery-updated",
        "gallery-update-failed",
        "gallery-reconstructed",
        "gallery-again-shared",
        // Batch 1129 H: where each share stands for its sender; Shared with me with no VRChat account linked, and its count.
        "gallery-delivery",
        "gallery-delivery-unlinked",
        "world-share-window",
        "world-share-public",
        "world-share-sending",
        "world-share-mid",
        "world-share-open",
        "world-share-detail",
        "world-card-menu",
    ] {
        scenarios.push(Scenario {
            name,
            page: if name.starts_with("world-") { Page::History } else { Page::Sessions },
            snapshot: {
                let mut snapshot = scenarios[0].snapshot.clone();
                if name == "gallery-delivery-unlinked" {
                    // No VRChat account linked: Orbiters says nothing is shared with this account (review H).
                    snapshot.shared_inbox = crate::controller::shared_inbox::Status { linked: Some(false), ..Default::default() };
                }
                snapshot
            },
            frames: 140,
            open_detail: name == "world-share-detail",
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: if name == "world-share-detail" { Some(WorldShot::default()) } else { None },
            home: None,
            library: None,
        });
    }
    // Events (the hero, the cards, the event's window and Invite me) and the communities' galleries in Photos & captures.
    for (name, frames) in [
        ("events", 140),
        ("events-enter-mid", 10),
        ("events-empty", 120),
        ("events-error", 120),
        ("events-search", 120),
        ("events-open", 150),
        ("events-open-mid", 66),
        ("events-open-card", 150),
        ("events-close-mid", 156),
        ("events-loading", 150),
        ("events-invite-busy", 150),
        ("events-invite-listed", 150),
        ("events-invite-friend", 150),
        ("events-invite-group", 150),
        ("events-invite-link", 150),
        ("events-invite-sent", 150),
        ("events-invite-n4n0", 150),
        ("events-pictures", 150),
        // Batch 1202: VRChat's calendar and VRC Search beside Orbiters' events.
        ("events-sources", 140),
        ("events-sources-cards", 140),
        ("events-cover-light", 140),
        ("events-cover-light-open", 150),
        ("events-sources-down", 140),
        ("events-signed-out", 140),
        ("events-open-vrchat", 150),
        ("events-open-merged", 150),
        ("gallery-community", 140),
        ("gallery-community-all", 140),
        ("gallery-community-one", 140),
        ("gallery-community-open", 150),
        ("gallery-community-open-mid", 86),
        ("gallery-community-event", 150),
        ("gallery-community-event-mid", 86),
    ] {
        scenarios.push(Scenario {
            name,
            page: if name.starts_with("events") { Page::Events } else { Page::Sessions },
            snapshot: scenarios[0].snapshot.clone(),
            frames,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: if name == "events-sources-cards" { 560.0 } else { 0.0 },
            world: None,
            home: None,
            library: None,
        });
    }
    vrchat_login::append(&mut scenarios);
    editor::append(&mut scenarios);
    projects_panel::append(&mut scenarios);
    gallery_layouts::append(&mut scenarios);
    device_pictures::append(&mut scenarios);
    photos_capture::append(&mut scenarios);
    gallery_assets::append(&mut scenarios);
    gallery_talk::append(&mut scenarios);
    floating::append(&mut scenarios);
    vr_audio::append(&mut scenarios);
    vrchat_bridge::append(&mut scenarios);
    launcher::append(&mut scenarios);
    groups::append(&mut scenarios);
    vrchat_kept::append(&mut scenarios);
    launcher_real::append(&mut scenarios);
    // REQUEST21 2: Settings in sub-tabs, with its search.
    settings_r21::append(&mut scenarios);
    // Stream F of 2026-11-30: Settings, My devices.
    devices::append(&mut scenarios);
    appearance::append(&mut scenarios);
    avatar_gun::append(&mut scenarios);
    public_avatars::append(&mut scenarios);
    social::append(&mut scenarios);
    // b1203: the linked accounts' card without a list: the first read under way, then why (a server without them, a
    // refused credential, Orbiters' refusal, no answer: Try again).
    let links_base = scenarios.iter().find(|s| s.name == "settings-vrchat-links").map(|s| s.snapshot.clone()).expect("settings-vrchat-links");
    for (name, unread) in [
        ("settings-vrchat-links-reading", None),
        ("settings-vrchat-links-not-offered", Some(crate::parts::vrchat_link::Unread::NotOffered)),
        ("settings-vrchat-links-refused", Some(crate::parts::vrchat_link::Unread::Refused { message: "Made-up refusal from the server.".into() })),
        ("settings-vrchat-links-unreachable", Some(crate::parts::vrchat_link::Unread::Unreachable)),
    ] {
        let mut snapshot = links_base.clone();
        snapshot.vrchat_link = crate::parts::vrchat_link::Status { read: false, open: true, unread, ..Default::default() };
        scenarios.push(Scenario { name, page: Page::Settings, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
    // b1203: Settings › VRChat account when its form cannot be offered (it always shows now): not signed in to Orbiters,
    // Orbiters said no, its answer not known yet. Home's card in the same states: launcher-vrchat-sign-in-* (launcher.rs).
    let signed_in = scenarios.iter().find(|s| s.name == "settings").map(|s| s.snapshot.clone()).expect("settings");
    for (name, account, refused) in [
        ("settings-vrchat-orbiters-first", crate::state::AccountState::SignedOut, false),
        ("settings-vrchat-not-open", signed_in.account.state.clone(), true),
        ("settings-vrchat-checking", signed_in.account.state.clone(), false),
    ] {
        let mut snapshot = with_account(&signed_in, account, None);
        (snapshot.vrchat_login.allowed, snapshot.vrchat_login.refused, snapshot.vrchat_login.user) = (false, refused, None);
        scenarios.push(Scenario { name, page: Page::Settings, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
    // Batch 1239: nobody signed in here, VRChat used through another of the member's computers, that one out of reach, offered
    // after a sign-out here, and that one's N4N0 too old for it.
    for name in ["settings-vrchat-through", "settings-vrchat-through-away", "settings-vrchat-through-offer", "settings-vrchat-through-older", "settings-vrchat-through-no-way"] {
        use crate::controller::vrchat_login::{Through, ThroughOffer};
        let mut snapshot = signed_in.clone();
        let me = orbiters_core::vrchat_api::User { id: "usr_00000000-0000-4000-8000-000000000000".into(), display_name: "Sample Me".into(), ..Default::default() };
        let login = &mut snapshot.vrchat_login;
        (login.allowed, login.refused, login.user, login.known) = (true, false, None, None);
        // For the made-up member the scene's service stands in as (`vrchat_kept::member`).
        login.verified_for = Some(orbiters_core::launcher::VerifiedFor { epoch: 1, member: "00000000000000000000000000000b29".into(), user: None });
        match name {
            "settings-vrchat-through-offer" => login.through_offer = Some(ThroughOffer::Use("Studio PC".into())),
            "settings-vrchat-through-older" => login.through_offer = Some(ThroughOffer::Update("Studio PC".into())),
            "settings-vrchat-through-no-way" => login.through_offer = Some(ThroughOffer::NoWay("Studio PC".into())),
            _ => {
                login.verified_for.as_mut().unwrap().user = Some(me.id.clone());
                login.user = Some(me);
                login.through = Some(Through { device: "made-up".into(), name: "Studio PC".into(), live: name == "settings-vrchat-through", acts: crate::controller::vrchat_login::Acts::Does });
            }
        }
        scenarios.push(Scenario { name, page: Page::Settings, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
    for (name, unavailable) in [("settings-frame", Some(false)), ("settings-input-retry", Some(true)), ("settings-walk-safety", None), ("settings-walk-left", None)] {
        let mut snapshot = signed_in.clone();
        snapshot.steamvr.running = true;
        snapshot.settings.n4n0.enabled = true;
        snapshot.settings.walk_boost.enabled = true;
        snapshot.steamvr.walk_path = Some(crate::state::WalkPath::PlaySpace(crate::state::WhyPlaySpace::UnsafePreview));
        // Switched off some metres from where the person stands.
        if name == "settings-walk-left" {
            (snapshot.settings.walk_boost.enabled, snapshot.steamvr.walk_path, snapshot.steamvr.walk_left) = (false, None, Some(12));
        }
        let toasts = unavailable.map(|u| vec![(toast::Kind::Warning, crate::ipc::controller_warning(u))]).unwrap_or_default();
        scenarios.push(Scenario { name, page: Page::Settings, snapshot, frames: 90, open_detail: false, toasts, pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
    // REQUEST20 4: Previous instances' Invite me answered: sent from the person's own VRChat account, the instance closed,
    // full, VRChat's pace, its session expired (Connect VRChat), and Orbiters' account unable without one (Connect VRChat).
    for name in INVITE_SHOTS {
        let mut snapshot = scenarios.iter().find(|s| s.name == "home-instances").map(|s| s.snapshot.clone()).expect("home-instances");
        if name != "home-invite-orbiters" {
            snapshot.vrchat_login.user = Some(orbiters_core::vrchat_api::User { id: "usr_00000000-0000-4000-8000-000000000000".into(), display_name: "Sample Me".into(), ..Default::default() });
        }
        scenarios.push(Scenario {
            name,
            page: Page::Home,
            snapshot,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::Instances, samples: true }),
            library: None,
        });
    }
    // The window's close button, its right-click menu open (batch 1129 A).
    scenarios.push(Scenario {
        name: "close-menu",
        page: Page::Home,
        snapshot: scenarios[0].snapshot.clone(),
        frames: 110,
        open_detail: false,
        toasts: vec![],
        pointer: None,
        scroll: 0.0,
        world: None,
        home: None,
        library: None,
    });
    // "Restart N4N0" while a recording runs (batch 1203 B): what it would interrupt, asked.
    scenarios.push(Scenario {
        name: "restart-ask",
        page: Page::Home,
        snapshot: {
            let mut s = scenarios[0].snapshot.clone();
            s.capture.state = CaptureState::Recording;
            s
        },
        frames: 120,
        open_detail: false,
        toasts: vec![],
        pointer: None,
        scroll: 0.0,
        world: None,
        home: None,
        library: None,
    });
    // Settings, About: "Uninstall Orbiters - N4N0…" and its dialog (batch 1203 A).
    for name in ["settings-uninstall", "settings-uninstall-dialog", "settings-uninstall-dialog-signed-in"] {
        let mut snapshot = scenarios[0].snapshot.clone();
        if name.ends_with("signed-in") {
            // Signed in to VRChat and one of My devices: both sign-outs are offered.
            snapshot.vrchat_login.user = Some(orbiters_core::vrchat_api::User { id: "usr_00000000-0000-4000-8000-000000000000".into(), display_name: "Sample Me".into(), ..Default::default() });
            snapshot.devices.state = crate::devices::State::Member;
        }
        scenarios.push(Scenario {
            name,
            page: Page::Settings,
            snapshot,
            frames: 170,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
    // Batch 1212: Settings, About, "Get every nightly" on an installed app of the nightly channel, off and on.
    for (name, on) in [("settings-every-nightly", false), ("settings-every-nightly-on", true)] {
        let mut snapshot = scenarios[0].snapshot.clone();
        snapshot.update.enabled = true;
        snapshot.update.channel = orbiters_update::channels::NIGHTLY.into();
        snapshot.update.chosen = true;
        snapshot.settings.every_nightly = on;
        scenarios.push(Scenario {
            name,
            page: Page::Settings,
            snapshot,
            frames: 170,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
    // Batch 1208: the Footprint card's switches and the Live card's graphs.
    usage_live::append(&mut scenarios);
    // Batch 1210: Avatar state renamed section, detected locomotion system, and "Keep my pose when I change avatar".
    {
        let mut with_loco = home.clone();
        with_loco.settings.n4n0.set_keep_pose(true);
        scenarios.push(Scenario {
            name: "avatar-state-locomotion",
            page: Page::Home,
            snapshot: with_loco,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::States, samples: true }),
            library: None,
        });
        let mut without_loco = home.clone();
        without_loco.n4n0.states.locomotion = None;
        without_loco.settings.n4n0.set_keep_pose(false);
        scenarios.push(Scenario {
            name: "avatar-state-no-locomotion",
            page: Page::Home,
            snapshot: without_loco,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::States, samples: true }),
            library: None,
        });
    }
    // Batch 1210: Video recording settings card under Capture & storage (showing Source FPS choice).
    scenarios.push(Scenario {
        name: "settings-video",
        page: Page::Settings,
        snapshot: {
            let mut s = scenarios[0].snapshot.clone();
            s.settings.video.fps = orbiters_core::video::VideoFps::Source;
            s.settings.video.framing = orbiters_core::video::FramingGuide::Ratio9x16;
            s.settings.video.crop_to_guide = true;
            s
        },
        frames: 120,
        open_detail: false,
        toasts: vec![],
        pointer: None,
        scroll: 0.0,
        world: None,
        home: None,
        library: None,
    });
    // Batch 1210: In-app video viewer and Trim & crop editor over Photos & captures.
    for name in ["gallery-video-viewer", "gallery-video-viewer-edit"] {
        scenarios.push(Scenario {
            name,
            page: Page::Sessions,
            snapshot: scenarios[0].snapshot.clone(),
            frames: 95,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
    // Batch 1210: Avatar state desktop empty state and saved states with "Keep sitting / laying state across avatar switch".
    {
        let mut empty = home.clone();
        empty.settings.n4n0.set_keep_pose(true);
        empty.n4n0.states.states.clear();
        empty.n4n0.states.avatars = vec![crate::state::AvatarView {
            id: "avtr_sample_fox".into(),
            name: Some("FoxGirl".into()),
            worn: true,
            states: vec![],
        }];
        empty.n4n0.states.avatar_id = Some("avtr_sample_fox".into());
        empty.n4n0.states.avatar_name = Some("FoxGirl".into());
        empty.n4n0.states.locomotion = Some(crate::state::LocomotionView {
            system_id: "gogoloco_1_8_6".into(),
            system_name: "GoGo Loco 1.8.6".into(),
            unwritable: vec![],
            has_float: true,
            secondary_systems: vec![],
        });
        scenarios.push(Scenario {
            name: "avatar-state-empty",
            page: Page::Home,
            snapshot: empty,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::States, samples: false }),
            library: None,
        });
        let mut saved = home.clone();
        saved.settings.n4n0.set_keep_pose(true);
        saved.n4n0.states.locomotion = Some(crate::state::LocomotionView {
            system_id: "gogoloco_1_8_6".into(),
            system_name: "GoGo Loco 1.8.6".into(),
            unwritable: vec![],
            has_float: true,
            secondary_systems: vec![],
        });
        let saved_for_settings = saved.clone();
        scenarios.push(Scenario {
            name: "avatar-state-saved",
            page: Page::Home,
            snapshot: saved,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: Some(HomeShot { page: MenuPage::States, samples: true }),
            library: None,
        });
        // Batch 1211: Settings' "Pose across avatars" card, the same switch and line as the Avatar state sheet.
        let mut settings_pose = saved_for_settings.clone();
        settings_pose.settings.n4n0.set_keep_pose(true);
        scenarios.push(Scenario {
            name: "settings-pose-carry",
            page: Page::Settings,
            snapshot: settings_pose,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
    // Batch 1210: Settings › Overlay & VR › Around VRChat's menus with per-hand ring switches.
    {
        let mut snapshot = scenarios[0].snapshot.clone();
        snapshot.settings.orbit.wheel = true;
        snapshot.settings.orbit.wheel_left = true;
        snapshot.settings.orbit.wheel_right = true;
        scenarios.push(Scenario {
            name: "settings-vr-rings",
            page: Page::Settings,
            snapshot,
            frames: 100,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
    // Batch 1211: Settings' Translation card on the desktop, with its Follow mouse turns switch (off, as it starts).
    {
        let mut snapshot = scenarios[0].snapshot.clone();
        snapshot.settings.translate.enabled = true;
        snapshot.settings.translate.window_on = true;
        snapshot.translate.set(crate::state::TranslateStatus { state: crate::state::TranslateState::Looking, shown: 3, lines: 5, look_ms: Some(214), ..Default::default() });
        scenarios.push(Scenario {
            name: "settings-follow-mouse",
            page: Page::Settings,
            snapshot,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
    // Batch 1227 round 7: VRChat's OSC off by the camera tools' rule while Orbiters' own OSC listens and advertises: the sidebar's Action Menu
    // row says so (never "OSC ready"), and so does Photos & captures' row; a port another program holds, named.
    for name in ["b1227-osc-line-home", "b1227-osc-line-home-port", "b1227-osc-line-home-tooltip", "capture-b1227-osc-line"] {
        let mut snapshot = scenarios[0].snapshot.clone();
        snapshot.vrchat.running = true;
        snapshot.settings.osc.enabled = true;
        snapshot.osc.enabled = true;
        snapshot.osc.listening = true;
        snapshot.osc.advertising = true;
        snapshot.osc.port = Some(53211);
        snapshot.osc.vrchat_silent = true;
        snapshot.osc.vrchat_port_taken = name.ends_with("-port").then_some(9000);
        scenarios.push(Scenario {
            name,
            page: Page::Home,
            snapshot,
            frames: 90,
            open_detail: false,
            toasts: vec![],
            // Over the sidebar's Action Menu row: its tip, the whole how-to.
            pointer: name.ends_with("-tooltip").then(|| egui::pos2(110.0, 712.0)),
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
    // Last: they read a picture folder on another drive, and what comes after them can wait on a slow or failing one.
    gallery_folders::append(&mut scenarios);
    // Batch 1212: title bar Free space shortcut & popup, narrow title bar, video tiles/modal, Instance popup with pictures.
    ui_window::append(&mut scenarios);
    // Batch 1213: the quieter Free space shortcut, the project cards' Update, the studio's Save / Discard.
    b1213_window::append(&mut scenarios);
    b1214_db::append(&mut scenarios);
    b1214_fpv::append(&mut scenarios);
    // Batch 1214 items 18-19: Create event from Events and from a group's page.
    b1214_events::append(&mut scenarios);
    // Batch 1214: Quick clean's live amount while VRChat runs, its progress bar.
    b1214_clean::append(&mut scenarios);
    // Batch 1214: the thumbnail studio kept open after a save that kept part of it.
    b1214_studio::append(&mut scenarios);
    // Batch 1214, review UP-13: Settings' Updates row after an incomplete look, and after a complete one.
    b1214_updates::append(&mut scenarios);
    // Batch 1215: the Automation tab, Auto-Accept requests, the tab's friend alerts, the boop choice.
    b1215_auto::append(&mut scenarios);
    // Mac 2026-12-13: real videos listed, played, trimmed, cropped and saved on a Mac (and the Manual 3D pic card on its desktop).
    mac_video::append(&mut scenarios);
    // Batch 1215: the VR motion recorder's switch in Settings › In the headset, off and on.
    b1215_optim::append(&mut scenarios);
    // Batch 1215: Explore groups, from Home's Groups title, on a large made-up graph.
    b1215_groups::append(&mut scenarios);
    // Batch 1215, issues cycle 2: Settings' Updates row when Windows blocked the update's setup, and as usual.
    b1215_issues::append(&mut scenarios);
    // Batch 1216: the favourite headset and the programs that start with VRChat, under Home's Play buttons and in Settings.
    b1216_headset::append(&mut scenarios);
    // Batch 1215: an event's live instances, Join now, Create event's rounded preview corner.
    b1215_events::append(&mut scenarios);
    // Batch 1215: Settings' database backup, Photos & captures' card size, the left pane in development mode.
    b1215_misc::append(&mut scenarios);
    // Batch 1216 (shell): Settings under the side's statuses, Automation in the side once there is one, Explore's crawl.
    b1216_shell::append(&mut scenarios);
    // Batch 1216, issues cycle 3: a part of the app Windows blocks, said beside the name and in Settings, About.
    b1216_issues::append(&mut scenarios);
    // Batch 1216: release notes in Markdown, What's new at the first start of a new stable version, About's notes.
    b1216_changelog::append(&mut scenarios);
    b1246_downloads::append(&mut scenarios);
    // Batch 1217 V5-V7: the hand player's light switches in Settings > N4N0.
    b1217_player_light::append(&mut scenarios);
    // Batch 1219 tools-ui: desktop Close all Cancel, Home VRCVideoCacher progress, Unity projects Update all.
    b1219_tools::append(&mut scenarios);
    // Batch 1219 (social-player): dedicated desktop World view, Social friend list, Home hand-player gating.
    b1219_social_player::append(&mut scenarios);
    // Batch 1292: under the hand player, where its video is seen.
    b1292_small::append(&mut scenarios);
    // Batch 1220 (desktop-polish): immediate Update feedback, recording toast + gallery highlight, Home idle Close all, VRChat link UX.
    b1220_desktop_polish::append(&mut scenarios);
    b1222_desktop_ux_trim::append(&mut scenarios);
    // Batch 1227 (truth): the calibration check's switch in Settings › In the headset, off with its last file, on, and before any.
    b1227_truth::append(&mut scenarios);
    // Batch 1233: the tools' list with its icons, the boop emojis over a friend's profile.
    b1233_rows::append(&mut scenarios);
    // Batch 1229 (measure): the 3D picture timings' switch beside it, off and on.
    b1229_measure::append(&mut scenarios);
    // Batch 1233: VR settings, its tile and its page in every state.
    b1233_vr_settings::append(&mut scenarios);
    b1235_play_space::append(&mut scenarios);
    // Batch 1304: where N4N0 shows, in Settings.
    b1304_where::append(&mut scenarios);
    b1235_quality::append(&mut scenarios);
    // Second Mac pass of 2026-12-21: Home's Close of the session Home started, in its states.
    mac_b1221_ui2::append(&mut scenarios);
    // Batch 1233: a tick put back over SteamVR's lost switch, and a ticked tool that is gone.
    b1233_tools::append(&mut scenarios);
    // Batch 1234: Select from Social, and Automation's rows with their people's pictures.
    b1234_rows::append(&mut scenarios);
    // Batch 1233, row 26: Explore groups in 3D.
    b1233_groups_3d::append(&mut scenarios);
    // Production issues of 2026-12-23: a full disk, said once, and an update that does not fit on it.
    b1223_prod::append(&mut scenarios);
    // Batch 1214: Settings' N4N0 card says what N4N0 takes of the avatar's 256 synced bits, and what an update of N4N0 frees.
    if let Some(base) = scenarios.iter().find(|s| s.name == "n4n0-bot-hidden").map(|s| s.snapshot.clone()) {
        for (name, bits) in [("n4n0-synced-bits-older", (121u16, Some(87u16))), ("n4n0-synced-bits", (87, None))] {
            let mut snapshot = base.clone();
            snapshot.n4n0.synced_bits = Some(bits);
            scenarios.push(Scenario {
                name,
                page: Page::Settings,
                snapshot,
                frames: 90,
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
    // Batch 1216: History, Visited worlds and Video history in one timeline ([`stage_history`]): all of it, the
    // worlds alone, a search, a search nothing matches, nothing yet, and further down the days.
    if let Some(base) = scenarios.iter().find(|s| s.name == "videos").map(|s| s.snapshot.clone()) {
        for (name, scroll) in [("history", 0.0), ("history-worlds", 0.0), ("history-search", 0.0), ("history-nothing-found", 0.0), ("history-empty", 0.0), ("history-scrolled", 700.0), ("history-peer", 0.0)] {
            scenarios.push(Scenario {
                name,
                page: Page::History,
                snapshot: base.clone(),
                frames: 90,
                open_detail: false,
                toasts: vec![],
                pointer: None,
                scroll,
                world: None,
                home: None,
                library: None,
            });
        }
    }
    // Batch 1222: the apps that start with VRChat, on a Mac.
    mac_b1222::append(&mut scenarios);
    projects_elsewhere::append(&mut scenarios);
    made_on::append(&mut scenarios);

    // Translation on a Mac's desktop: off, macOS not letting the app see the game, the models on their way, a download that failed, and translating. Sample figures.
    #[cfg(target_os = "macos")]
    if let Some(base) = scenarios.iter().find(|s| s.name == "settings-translate-stopped").map(|s| s.snapshot.clone()) {
        use crate::state::{TranslateState as T, TranslateStatus};
        let failed = T::Problem { key: "The text reader could not be downloaded.".into(), detail: Some("The connection was closed before the file was whole.".into()) };
        for (name, state) in [
            ("settings-translate-mac-off", None),
            ("settings-translate-mac-not-allowed", Some(T::Problem { key: "VRChat's window cannot be read here.".into(), detail: None })),
            ("settings-translate-mac-no-game", Some(T::NoVrchat)),
            ("settings-translate-mac-downloading", Some(T::Downloading { done: 12_000_000, total: 39_000_000 })),
            ("settings-translate-mac-failed", Some(failed)),
            ("settings-translate-mac-on", Some(T::Looking)),
        ] {
            let mut snapshot = base.clone();
            snapshot.steamvr.running = false;
            snapshot.settings.translate.turn(state.is_some());
            snapshot.translate.set(TranslateStatus { shown: 5, lines: 7, look_ms: matches!(state, Some(T::Looking)).then_some(430), state: state.unwrap_or_default(), ..Default::default() });
            if name.ends_with("not-allowed") {
                snapshot.launcher.desktop_game = Some(42);
                snapshot.orbit.set(crate::state::OrbitStatus { needs: Some(crate::state::OrbitNeeds::ScreenRecording), ..Default::default() });
            }
            scenarios.push(Scenario { name, page: Page::Settings, snapshot, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
        }
    }

    // Batch 1235: the other VRChat tools kept up to date while they are closed.
    b1235_tools::append(&mut scenarios);
    b1235_effects::append(&mut scenarios);
    b1237_calls::append(&mut scenarios);
    // Batch 1239: a person's window, their groups and what they wear.
    b1239_person::append(&mut scenarios);
    b1236_other_tools::append(&mut scenarios);
    // Batch 1237: the Automation page, its editor, and the ways in.
    b1237_automation::append(&mut scenarios);
    b1239_play::append(&mut scenarios);
    b1246_automations::append(&mut scenarios);
    b1239_toasts::append(&mut scenarios);
    b1239_download::append(&mut scenarios);
    b1252_home::append(&mut scenarios);
    b1252_figure::append(&mut scenarios);
    appearance::append_glass(&mut scenarios);
    // Batch 1253: Play in VR on a Mac.
    mac_b1253_vr::append(&mut scenarios);
    mac_b1268_vr_wifi::append(&mut scenarios);
    // Batch 1260: the friends' graph, and Explore groups' placements and pictures.
    b1260_graph::append(&mut scenarios);
    // Batch 1260: small things that were in the way.
    b1260_quick::append(&mut scenarios);
    // Batch 1260: the people of the friends list.
    b1260_people::append(&mut scenarios);
    b1260_avatar::append(&mut scenarios);
    b1317_shapes::append(&mut scenarios);
    b1292_small::append_still(&mut scenarios);
    // Batch 1260: an avatar put on with no VRChat sign-in.
    b1260_wear::append(&mut scenarios);
    // Batch 1261: the N4N0 mark's animations.
    b1261_logo::append(&mut scenarios);
    b1284_desktop::append(&mut scenarios);
    b1306_hand::append(&mut scenarios);
    b1264_worn::append(&mut scenarios);
    b1282_new_year::append(&mut scenarios);
    b1282_new_year::over_any(&mut scenarios);
    b1299_morph::append(&mut scenarios);
    // Batch 1310: the desktop's cards.
    b1310_popup::append(&mut scenarios);
    // Batch 1314: Home arranged, in the window.
    b1314_home::append(&mut scenarios);
    b1329_own_menu::append(&mut scenarios);
    // Batch 1329: the friends in common, in a profile and in the graph.
    b1329_common::append(&mut scenarios);

    // Home's music is the overlay's sample song, never what this computer plays.
    crate::media::watcher().stand_in(crate::media::Reading {
        // Its own volume as Windows' mixer has it (Enzo, 2026-11-16: the card sets the app playing only).
        media: Some(orbiters_n4n0_core::menu::Media {
            sound: orbiters_n4n0_core::menu::AppSound::Level(orbiters_n4n0_core::menu::Volume { percent: 35, muted: false }),
            ..crate::overlay::menu_pages::sample_media()
        }),
        volume: Some(orbiters_n4n0_core::menu::Volume { percent: 40, muted: false }),
        art: Some(std::sync::Arc::new(crate::media::Art { key: crate::overlay::menu_pages::SAMPLE_ART.into(), rgb: crate::overlay::menu_pages::sample_art() })),
    });

    let layers = match layers {
        Some((n, of)) => Some((n?, of?.max(1))),
        None => None,
    };
    let mut gpu = if layers.is_some() { None } else { Some(Offscreen::new()?) };
    // The SteamVR dashboard's tab, the window's Home: its scenes beside the window's (batch 1130 P).
    if let (Some("dashboard"), Some(gpu)) = (only.as_deref(), gpu.as_mut()) {
        return dashboard::shots(gpu, &out, &scenarios, scale);
    }
    // The same Home as the first page of our own Quick Menu, before VRChat has an instance (batch 1291).
    if only.as_deref() == Some("b1291-menus") {
        return b1291_menus::shots(&out, &scenarios);
    }
    if only.as_deref() == Some("b1332-free-space-arranging") {
        return b1314_home::free_space_shots(&out, &scenarios);
    }
    if only.as_deref() == Some("b1314-tools") {
        return b1314_home::tools_shots(&out, &scenarios);
    }
    if only.as_deref() == Some("b1314-home") {
        return b1314_home::shots(&out, &scenarios);
    }
    // Home as the headset of a Mac gets it, through the panel's own file.
    #[cfg(target_os = "macos")]
    if only.as_deref() == Some("mac-headset") {
        return mac_headset_panel::shots(&out, &scenarios);
    }
    if let (Some("b1237-morphs"), Some(gpu)) = (only.as_deref(), gpu.as_mut()) {
        let list = scenarios.iter().find(|s| s.name == "b1237-automation-list").context("the list's scene")?.snapshot.clone();
        return b1237_automation::morphs(gpu, &out, &settings, scale, vec2(width, height), list);
    }
    if let (Some("b1239-live"), Some(gpu)) = (only.as_deref(), gpu.as_mut()) {
        return b1239_play::live(gpu, &out, &settings, scale, vec2(width, height), &scenarios);
    }
    if let (Some("b1239-pads"), Some(gpu)) = (only.as_deref(), gpu.as_mut()) {
        return b1239_play::pads(gpu, &out, &settings, scale, vec2(width, height), &scenarios);
    }
    if let (Some(only @ ("b1239-film" | "b1239-film-mine" | "b1239-pace")), Some(gpu)) = (only.as_deref(), gpu.as_mut()) {
        return b1239_play::film(gpu, &out, &settings, scale, vec2(width, height), &scenarios, only);
    }
    let mut missing = std::collections::BTreeSet::new();
    for (at, mut sc) in scenarios.into_iter().enumerate() {
        if layers.is_some_and(|(n, of)| at % of != n) {
            continue;
        }
        // `--only a,b,c`: several scenarios in one run (the scenarios are made once).
        if only.as_deref().is_some_and(|list| list.split(',').all(|o| {
            o != sc.name
                && !(o == "vrchat-login" && sc.name.starts_with("vrchat-login-"))
                && !(o == "r21" && sc.name.starts_with("r21-"))
                && !(o == "appearance" && sc.name.starts_with("appearance-"))
                && !(o == "editor" && sc.name.starts_with("editor-"))
                && !(o == "kept" && sc.name.starts_with("kept-"))
                && !(o == "b1235-quality" && sc.name.starts_with("b1235-quality-"))
                && !(o == "groups" && sc.name.starts_with("groups-"))
                && !(o == "history" && sc.name.starts_with("history-"))
                && !(o == "mac-b1253" && sc.name.starts_with("mac-b1253-"))
                && !(o == "mac-b1268" && sc.name.starts_with("mac-b1268-"))
                && !(o == "launcher" && sc.name.starts_with("launcher-") && !sc.name.starts_with("launcher-small"))
                && !(o == "sharing" && (sc.name.starts_with("gallery-") || sc.name.starts_with("world-share")))
                && !(o == "events" && (sc.name.starts_with("events") || sc.name.starts_with("gallery-community")))
        })) {
            continue;
        }
        // These read a real Unity project: a run with no scene named goes on without them.
        if only.is_none() && sc.name.starts_with("projects-preview-native") && std::env::var_os("ORBITERS_PREVIEW_PROJECT").is_none() {
            continue;
        }
        // Walked for their layers: nothing of the network's or of this computer's.
        if layers.is_some() && (sc.name.ends_with("-live") || sc.name.starts_with("real-")) {
            continue;
        }
        vrchat_kept::prepare(&mut sc);
        b1215_misc::prepare(sc.name);
        let mut size = vec2(width, height);
        if sc.name == "b1314-window-narrow" {
            size.x = 900.0;
        }
        if sc.name == "title-free-space-narrow" {
            size.x = 760.0;
        }
        if layers.is_some() {
            // The narrow windows' scenes, in one.
            match sc.name {
                name if name.starts_with("launcher-small") || name.starts_with("mac-b1253-vr-small") || matches!(name, "graph-button-narrow" | "graph-friends-narrow") => size.x = 880.0,
                "projects-preview-sheet" => size.x = 1040.0,
                _ => {}
            }
            sc.snapshot.settings.picture_folders = vec![out.join("unplugged")];
        }
        let path = out.join(format!("{}.png", sc.name));
        // What only shows with a GPU is laid out with one: a project's 3D preview.
        if layers.is_some() && sc.name == "projects-preview-open" && gpu.is_none() {
            let mut gpu = Offscreen::new()?;
            missing.extend(render(Some(&mut gpu), &sc, scale, size, &path, frames)?);
        } else {
            missing.extend(render(gpu.as_mut(), &sc, scale, size, &path, frames)?);
        }
        println!("{}", path.display());
    }
    // Whatever shows over the page says so as it is shown (`orbiters_ui::front`).
    anyhow::ensure!(missing.is_empty(), "layers over the page that do not say they are shown:\n{}", missing.into_iter().collect::<Vec<_>>().join("\n")); // i18n: not shown
    Ok(())
}

/// Events and the communities' galleries on this frame of their scenario: the fixture staged, a window opened (out of
/// the hero, a card, a gallery picture or an event gallery's card) on the member's invites the name says.
fn stage_events(ctx: &egui::Context, app: &mut App, sc: &Scenario, f: u32) {
    use crate::pages::events::Ask;
    let dir = sc.snapshot.settings.sessions_dir.clone();
    if sc.page == Page::Events {
        if f == 0 {
            app.events_mut().stage(sc.name, &dir);
        }
        let open_at = match sc.name {
            "events-open-mid" => Some(sc.frames - 6),
            n if n.starts_with("events-open") || n == "events-cover-light-open"
                || n.starts_with("events-invite")
                || n == "events-loading"
                || n == "events-close-mid"
                || n == "events-pictures" =>
            {
                Some(60)
            }
            _ => None,
        };
        if open_at == Some(f) {
            let friend = |is: bool| orbiters_core::community::Friend {
                is_friend: Some(is),
                accepting: false,
                account: Some(orbiters_core::community::InviteAccount {
                    name: Some("OrbitPhotoClub".into()),
                    vrchat_id: Some("usr_c0ffee00-0000-4000-8000-000000000001".into()),
                }),
            };
            let ask = match sc.name {
                "events-invite-busy" => Ask::Busy("Signing you up…"),
                "events-invite-listed" => Ask::Listed { friend: Some(friend(true)) },
                "events-invite-friend" => Ask::Listed { friend: Some(friend(false)) },
                "events-invite-group" => Ask::Group,
                "events-invite-link" => Ask::Link,
                "events-invite-sent" => Ask::Sent("Invite sent"),
                "events-invite-n4n0" => Ask::Befriend { name: "Orbiters".into(), link: "https://vrchat.com/home/user/usr_orbiters".into() },
                _ => Ask::Idle,
            };
            let n = match sc.name {
                "events-open-card" | "events-open-merged" => 1,
                "events-cover-light-open" => 0,
                "events-open-vrchat" => app.events_mut().index_of("vrchat-cal_s4").unwrap_or(0),
                _ => 0,
            };
            app.events_mut().open_card(ctx, n, &[("main", ask)], sc.name == "events-loading", sc.name == "events-pictures");
        }
        if sc.name == "events-close-mid" && f + 6 == sc.frames {
            app.events_mut().close_window();
        }
        return;
    }
    let gallery = app.sessions_mut().gallery_mut();
    if f == 1 || f == 46 {
        gallery.stage_community(sc.name, &dir);
    }
    let open_at = if sc.name.ends_with("-mid") { sc.frames - 6 } else { 80 };
    if f == open_at {
        if sc.name.starts_with("gallery-community-open") {
            let shown = gallery.shown().to_vec();
            gallery.community_mut().open_nth(ctx, 0, &shown);
        }
        if sc.name.starts_with("gallery-community-event") {
            gallery.open_community_event(ctx);
        }
    }
}

/// Frames past a scenario's shot, and how many of the last frames are written each.
#[derive(Clone, Copy, Default)]
struct Frames {
    extend: u32,
    sequence: u32,
}

/// Draws `sc` and keeps its picture; without a `gpu`, only lays its frames out. The layers over the page that did not say
/// they are shown, in any of its frames ([`orbiters_ui::front::missing`]).
fn render(mut gpu: Option<&mut Offscreen>, sc: &Scenario, scale: f32, size: Vec2, path: &std::path::Path, run: Frames) -> anyhow::Result<std::collections::BTreeSet<String>> {
    let mut missing = std::collections::BTreeSet::new();
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let ctl = Controller::new(sc.snapshot.settings.clone());
    vrchat_kept::member(&ctl, sc);
    b1215_auto::before(&ctl, sc);
    crate::pages::launcher::vr_start::set_fixture(
        b1216_headset::fixture(sc.name)
            .or_else(|| b1219_tools::fixture(sc.name))
            .or_else(|| b1233_tools::fixture(sc.name))
            .or_else(|| b1220_desktop_polish::fixture(sc.name))
            .or_else(|| b1233_rows::fixture(sc.name))
            .or_else(|| mac_b1222::fixture(sc.name)),
    );
    b1216_shell::before(&ctl, sc);
    b1236_other_tools::before(sc.name);
    b1237_automation::before(&ctl, sc);
    b1239_play::before(&ctl, sc);
    b1246_automations::before(&ctl, sc);
    ctl.set_snapshot(sc.snapshot.clone());
    // Batch 1201 C round 3: the scene's alerts kept the way the friend menu keeps them (the service's own path, its file included).
    if sc.name.starts_with("launcher-b1201c3") {
        use crate::controller::friend_watch::Command;
        for w in &sc.snapshot.friend_watch.watches {
            ctl.friend_watch_command(Command::Watch { friend: w.friend.clone(), when: w.when, contains: w.contains.clone(), every: w.every });
        }
        let kept: Vec<(u64, bool)> = ctl.view().friend_watch.watches.iter().map(|w| (w.id, w.contains.as_deref() == Some("late"))).collect();
        for (id, off) in kept {
            if off {
                ctl.friend_watch_command(Command::Switch { id, on: false });
            }
        }
    }
    let backend: Ctl = std::sync::Arc::new(Local::new(ctl.clone()));
    let mut world_opened = false;
    let mut share_staged = false;
    let mut library_staged = false;
    // A press staged on the last frame, released on this one (with its button).
    let mut release: Option<Pos2> = None;
    let mut release_button = egui::PointerButton::Primary;
    backend.attach(&ctx);
    let mut app = App::offline(backend);
    if sc.name == "vrchat-login-entering-password" {
        app.stage_vrchat_login();
    }
    if let Some(gpu) = gpu.as_deref() {
        app.set_gpu(crate::gpu::Handles::of_offscreen(gpu));
    }
    let total = sc.frames + run.extend;
    // A Settings scene that shows its own setting (its sub-tab, scrolled to it) needs no wheel to get there.
    let mut staged = false;
    for f in 0..total {
        let t = f as f64 / 60.0;
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(t), ..Default::default() };
        input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(scale), focused: Some(true), ..Default::default() });
        // A scene that shows a tooltip (`-tooltip`): the pointer comes once and stays still, as a hand on a mouse does; sent
        // again each frame, egui takes it for a move and never opens the tooltip.
        let there = b1260_avatar::pointer(&ctx, &mut app, sc.name).or_else(|| b1261_logo::pointer(&ctx, sc.name, f)).or_else(|| b1284_desktop::pointer(&ctx, sc.name)).or(sc.pointer);
        if let Some(p) = there.filter(|_| f == 0 || !sc.name.ends_with("-tooltip")) {
            input.events.push(Event::PointerMoved(p));
        }
        // A scene named `-right-click`: a right press where its pointer is, half a second before the capture (batch 1201 C: a friend row's menu).
        if let (true, Some(p)) = (sc.name.ends_with("-right-click"), sc.pointer) {
            if f + 30 == sc.frames || f + 29 == sc.frames {
                input.events.push(Event::PointerButton { pos: p, button: egui::PointerButton::Secondary, pressed: f + 30 == sc.frames, modifiers: egui::Modifiers::NONE });
            }
        }
        // `ORBITERS_SCREENSHOT_SCROLL`: any scene, further down (what is under `ORBITERS_SCREENSHOT_SCROLL_X`, 760 without it).
        let wanted = std::env::var("ORBITERS_SCREENSHOT_SCROLL").ok().and_then(|s| s.parse::<f32>().ok());
        if let (Some(scroll), true) = (wanted, f + 30 == sc.frames) {
            let x = std::env::var("ORBITERS_SCREENSHOT_SCROLL_X").ok().and_then(|x| x.parse().ok()).unwrap_or(760.0);
            input.events.push(Event::PointerMoved(pos2(x, 500.0)));
            input.events.push(Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -scroll), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE, source: egui::MouseWheelSource::Wheel });
        }
        if sc.scroll != 0.0 && f + 30 == sc.frames && !staged {
            input.events.push(Event::PointerMoved(sc.pointer.unwrap_or(pos2(760.0, 500.0))));
            input.events.push(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -sc.scroll),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
                source: egui::MouseWheelSource::Wheel,
            });
        }
        if f == 0 {
            app.set_page(sc.page, t);
            if matches!(sc.name, "settings-frame" | "settings-input-retry") {
                app.open_settings("n4n0.menu-button", t);
            }
            if matches!(sc.name, "settings-walk-safety" | "settings-walk-left") {
                app.open_settings("vr.walk", t);
            }
            #[cfg(target_os = "macos")]
            if sc.name == "mac-calls-account" {
                app.open_settings("n4n0.calls-now", t);
            }
            // Round 5: the Footprint card, in Settings' N4N0 group.
            if sc.name == "n4n0-footprint-c5" {
                app.open_settings("n4n0.footprint", t);
            }
            // Translation's card, in Settings' Language & translation (its On button and memory line, batch 1203).
            if sc.name.starts_with("settings-translate") {
                app.open_settings("translate.on", t);
            }
            // Batch 1201 C round 8: Settings' Sounds card.
            if sc.name == "settings-sounds-c8" {
                app.open_settings("voice.sounds", t);
            }
            // Batch 1211: the Translation card's Follow mouse turns switch.
            if sc.name == "settings-follow-mouse" {
                app.open_settings("translate.mouse", t);
            }
            // Batch 1214: Settings' N4N0 card, its synced parameter bits line under Show N4N0.
            if sc.name.starts_with("n4n0-synced-bits") {
                app.open_settings("n4n0.show-bot", t);
            }
            // Batch 1211: Settings' "Pose across avatars" card.
            if sc.name == "settings-pose-carry" {
                app.open_settings("n4n0.keep-pose", t);
            }
            // Batch 1210: Settings' Video recording card.
            if sc.name == "settings-video" {
                app.open_settings("capture.video-folder", t);
            }
            // Batch 1214: the Video recording card's 1st person switches.
            if sc.name == "b1246-mic-settings" {
                app.open_settings("capture.video-mic", t);
            }
            if sc.name == "settings-fpv" {
                app.open_settings("capture.video-overlay-record", t);
            }
            // Batch 1215: the VR motion recorder's switch.
            if sc.name.starts_with("settings-flight-recorder") {
                app.open_settings("vr.flight-recorder", t);
            }
            // Batch 1264: the avatar worn in the headset, its switch.
            if sc.name.starts_with("settings-avatar-in-vr") {
                app.open_settings("vr.avatar", t);
            }
            if sc.name == "settings-vr-rings" {
                app.open_settings("vr.wheel-left", t);
            }
            // The Capture tab's scenes: Photos & captures, its capture element open where the tab showed it (REQUEST21 5).
            if let Some(part) = capture_part(sc.name) {
                app.open_capture(part, t);
            }
            if sc.name == "appearance-home-bg-see-through" {
                crate::see_through::made();
            }
            if sc.page == Page::Settings {
                staged = appearance::stage(&mut app, sc.name, t) || settings_r21::stage(&mut app, sc.name, t) || devices::stage(&mut app, sc.name, t) || b1216_headset::stage(&mut app, sc.name, t) || b1233_tools::stage(&mut app, sc.name, t) || b1217_player_light::stage(&mut app, sc.name, t) || b1227_truth::stage(&mut app, sc.name, t) || b1229_measure::stage(&mut app, sc.name, t) || b1235_quality::stage(&mut app, sc.name, t) || b1235_tools::stage(&mut app, sc.name, t) || b1236_other_tools::stage(&mut app, sc.name, t) || b1235_effects::stage(&mut app, sc.name, t) || b1237_calls::stage(&mut app, sc.name, t) || mac_b1222::stage(&mut app, sc.name, t);
            }
            if sc.name.starts_with("usage-live") {
                usage_live::stage(&ctx, &mut app, sc.name);
            }
            if sc.name.starts_with("avatar-gun") {
                avatar_gun::stage(&ctx, &mut app, sc.name);
            }
            if sc.name.starts_with("public-avatars") {
                public_avatars::stage(&ctx, &mut app, sc.name);
            }
            if sc.name.starts_with("b1252-figure") {
                b1252_figure::stage(&ctx, &mut app, sc.name);
            } else if sc.name.starts_with("b1252-") {
                b1252_home::stage(&ctx, &mut app, sc.name);
            }
            b1260_wear::stage(&ctx, &mut app, sc.name);
            if sc.name.starts_with("b1292-player") {
                b1292_small::stage(&ctx, &mut app, sc.name);
            }
            if sc.name.starts_with("b1219-") {
                b1219_social_player::stage(&ctx, &mut app, sc.name);
            }
            if sc.name.starts_with("projects-") || sc.name.starts_with("capture-toolkit") {
                app.projects_mut().stage(&ctx, sc.name);
            }
            if sc.name.starts_with("projects-preview") || sc.name == "projects-stills" {
                app.projects_mut().stage_preview(sc.name);
            }
            if sc.name.starts_with("videos") || sc.name == "history" || sc.name.starts_with("history-") {
                stage_history(&ctx, &mut app, sc.name);
                if sc.name == "history-peer" {
                    // One visit reported by two recorders, absent from the local JSON history.
                    let db = orbiters_core::history_store::open(std::path::Path::new(":memory:"))?;
                    db.execute_batch("INSERT INTO stays VALUES -- i18n: not shown (screenshot fixture)
                        (unixepoch()-14000,'wrld_009442aa-7777-4d3e-9111-aabbccddeeff',1,1800,'Starlight Pier','4125'),
                        (unixepoch()-13980,'wrld_009442aa-7777-4d3e-9111-aabbccddeeff',3,1780,'Starlight Pier','4125');
                        INSERT INTO watched VALUES(unixepoch()-13600,'https://example.test/tide',1,'High Tide','Starlight Pier');")?;
                    app.history_mut().stand_in_stored(orbiters_core::history_import::timeline(&db));
                }
            }
        }
        launcher::stage(&ctx, &mut app, sc.name, f, sc.frames, t);
        b1252_home::wait(&ctx, &mut app, sc.name, f);
        b1260_avatar::stage(&ctx, &mut app, sc.name, f);
        b1317_shapes::stage(&ctx, &mut app, sc.name, f);
        b1329_own_menu::stage(&ctx, &mut app, sc.name, f);
        b1284_desktop::stage(&ctx, &mut app, sc.name, f);
        b1306_hand::stage(&ctx, &mut app, sc.name, f);
        b1314_home::stage(&ctx, &mut app, sc, f);
        input.events.extend(b1306_hand::events(&ctx, sc.name, f));
        b1292_small::still(&ctx, &mut app, sc.name, f);
        b1239_person::stage(&ctx, &mut app, sc.name, &sc.snapshot, f);
        social::stage(&ctx, &mut app, sc.name, f);
        groups::stage(&ctx, &mut app, sc.name, &sc.snapshot, f);
        b1215_groups::stage(&ctx, &mut app, sc.name, &sc.snapshot, f);
        b1216_shell::stage(&ctx, &mut app, sc.name, &sc.snapshot, f);
        b1233_groups_3d::stage(&ctx, &mut app, sc.name, &sc.snapshot, f);
        input.events.extend(b1233_groups_3d::act(sc.name, f, size));
        b1260_graph::stage(&ctx, &mut app, sc.name, &sc.snapshot, f);
        input.events.extend(b1260_graph::act(sc.name, f, size));
        b1329_common::stage(&ctx, &mut app, sc.name, f);
        input.events.extend(b1329_common::act(sc.name, f));
        b1299_morph::stage(&ctx, &mut app, sc.name, &sc.snapshot, f);
        input.events.extend(b1299_morph::act(&ctx, &mut app, sc.name, f));
        b1214_events::stage(&mut app, sc.name, f);
        b1215_events::stage(&ctx, &mut app, sc.name, f);
        vrchat_kept::stage(&mut app, sc.name, f);
        launcher_real::stage(&ctx, &mut app, sc.name, f);
        b1219_tools::stage(&ctx, sc.name, f);
        b1233_rows::stage(&ctx, &mut app, sc.name, &sc.snapshot, f);
        b1234_rows::stage(&ctx, &mut app, sc, f, t);
        b1237_automation::stage(&ctx, &mut app, sc, f);
        b1239_play::stage(&ctx, &mut app, sc, f);
        b1260_quick::stage(&ctx, &mut app, sc, f);
        b1260_people::stage(&ctx, &mut app, sc.name, f);
        b1246_automations::stage(&ctx, &mut app, sc, f);
        b1239_toasts::stage(&ctx, &mut app, sc.name, f);
        b1261_logo::stage(&mut app, sc.name, f);
        mac_b1221_ui2::stage(&ctx, &mut app, sc.name, f);
        b1220_desktop_polish::stage(&ctx, &mut app, sc.name, f, t);
        b1216_changelog::stage(&mut app, sc.name, f, t);
        b1246_downloads::stage(&mut app, sc.name, f, t);
        b1282_new_year::stage(&mut app, sc.name, f, t);
        // What the person does on this frame of a Unity projects scenario: a press where a control was drawn.
        if let Some(p) = release.take() {
            input.events.push(Event::PointerButton { pos: p, button: release_button, pressed: false, modifiers: egui::Modifiers::NONE });
            release_button = egui::PointerButton::Primary;
        }
        if sc.name.starts_with("projects-") && f > 0 {
            use crate::pages::projects::Poke;
            let poke = app.projects_mut().stage_frame(sc.name, f);
            match poke.or_else(|| app.projects_mut().stage_preview_frame(sc.name, f)) {
                Some(Poke::Press(p)) => {
                    input.events.push(Event::PointerMoved(p));
                    input.events.push(Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE });
                    release = Some(p);
                }
                Some(Poke::Hold(p)) => {
                    input.events.push(Event::PointerMoved(p));
                    input.events.push(Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE });
                }
                Some(Poke::Hover(p)) => input.events.push(Event::PointerMoved(p)),
                Some(Poke::Context(p)) => {
                    input.events.push(Event::PointerMoved(p));
                    input.events.push(Event::PointerButton { pos: p, button: egui::PointerButton::Secondary, pressed: true, modifiers: egui::Modifiers::NONE });
                    release = Some(p);
                    release_button = egui::PointerButton::Secondary;
                }
                None => {}
            }
        }
        // Batch 1260: a "Sign in" or the Explorer points pressed where they were drawn.
        if let Some(p) = b1260_people::press(&ctx, sc.name, f).or_else(|| b1261_logo::press(&ctx, sc.name, f)).or_else(|| b1299_morph::press(&ctx, &mut app, sc.name, f)) {
            input.events.push(Event::PointerMoved(p));
            input.events.push(Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE });
            release = Some(p);
        }
        // The first card's "What is sent?" or "Refuse all" pressed where it was drawn.
        if let Some(label) = [("consent-start-open", "What is sent?"), ("consent-start-refused", "Refuse all")].into_iter().find(|(name, _)| *name == sc.name).map(|(_, label)| label) {
            if f == 0 {
                widgets::watch_controls();
            }
            if f == 50 {
                if let Some((r, _)) = widgets::control(&ctx, label) {
                    let p = r.center();
                    input.events.push(Event::PointerMoved(p));
                    input.events.push(Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE });
                    release = Some(p);
                }
            }
        }
        // The close button's right-click menu: a right press on the button, top right of the window.
        if sc.name == "close-menu" && f == 70 {
            let p = pos2(size.x - 4.0 - 22.0, 4.0 + 16.0);
            input.events.push(Event::PointerMoved(p));
            input.events.push(Event::PointerButton { pos: p, button: egui::PointerButton::Secondary, pressed: true, modifiers: egui::Modifiers::NONE });
            release = Some(p);
            release_button = egui::PointerButton::Secondary;
        }
        // Restart asked while something runs: the dialog grows from the close button.
        if sc.name == "restart-ask" && f == 60 {
            let close = Rect::from_min_size(pos2(size.x - 4.0 - 44.0, 4.0), vec2(44.0, 32.0));
            app.restart_or_ask(&ctx, close);
        }
        // Settings opened on About's Uninstall row (batch 1203 A); in the second, its button pressed where it was drawn.
        if sc.name.starts_with("settings-uninstall") && f == 10 {
            app.open_settings("app.uninstall", t);
        }
        if (sc.name.starts_with("b1214-updates-") || sc.name.starts_with("b1215-update-")) && f == 10 {
            app.open_settings("app.updates", t);
        }
        if matches!(sc.name, "b1216-blocked-settings" | "b1223-disk-full") && f == 10 {
            app.open_settings("app.updates", t);
        }
        if sc.name == "b1215-settings-db-backup" && f == 10 {
            app.open_settings("storage.db-backup", t);
        }
        if sc.name.starts_with("settings-every-nightly") && f == 10 {
            app.open_settings("app.every_nightly", t);
        }
        if sc.name.starts_with("settings-uninstall-dialog") {
            if f == 0 {
                widgets::watch_controls();
            }
            if f == 120 {
                if let Some((r, _)) = widgets::control(&ctx, "Uninstall…") {
                    let p = r.center();
                    input.events.push(Event::PointerMoved(p));
                    input.events.push(Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE });
                    release = Some(p);
                }
            }
        }
        // A Visited worlds card's right-click menu.
        if sc.name == "world-card-menu" && f == 70 {
            if let Some(r) = app.history_mut().first_card() {
                let p = r.center();
                input.events.push(Event::PointerMoved(p));
                input.events.push(Event::PointerButton { pos: p, button: egui::PointerButton::Secondary, pressed: true, modifiers: egui::Modifiers::NONE });
                release = Some(p);
                release_button = egui::PointerButton::Secondary;
            }
        }
        // Unity projects left for Settings and entered again (its pictures must stay drawn).
        if sc.name == "projects-revisit" && (f == 50 || f == 62) {
            app.set_page(if f == 50 { Page::Settings } else { Page::Projects }, t);
        }
        // (The real videos' scenes show the page as it lists this computer's files, not the made-up feed.)
        if sc.page == Page::Sessions && (f == 0 || f == 45) && !mac_video::NAMES.contains(&sc.name) {
            app.sessions_mut().stage_gallery(&ctx, sc.name);
        }
        ui_window::stage_app(&ctx, sc.name, f);
        b1214_clean::stage_app(&ctx, sc.name, f);
        b1215_auto::stage(&ctx, sc.name, f);
        // A card growing into its window (a twelfth of a second in, or settled), the window landing back on its card,
        // the requests window growing out of its button.
        if sc.page == Page::Sessions {
            let gallery = app.sessions_mut().gallery_mut();
            match sc.name {
                "gallery-open" | "gallery-close-mid" | "gallery-next" | "gallery-next-mid" if f == 70 => gallery.open_card(&ctx, 0),
                "gallery-next" if f == 100 => gallery.step_window(1),
                "gallery-next-mid" if f + 6 == sc.frames => gallery.step_window(1),
                "gallery-open-mid" if f + 6 == sc.frames => gallery.open_card(&ctx, 0),
                "gallery-close-mid" if f + 6 == sc.frames => gallery.close_window(),
                "gallery-requests-opening" if f + 6 == sc.frames => gallery.open_requests(),
                "gallery-requests-close" if f == 60 => gallery.open_requests(),
                "gallery-requests-close" if f == 120 => gallery.close_requests(),
                "gallery-instance-close" if f == 120 => gallery.close_instance(),
                // Cards chosen (the bar rising out of the bottom edge, or settled), lifted as a drag out starts (its drag
                // image written beside the shot), the bar saying what a drag copied; Copy public link just pressed.
                "gallery-select" | "gallery-drag-lift" if f == 70 => gallery.stage_select(3),
                "gallery-select-mid" if f + 5 == sc.frames => gallery.stage_select(2),
                "gallery-drag-lift" if f == 120 => gallery.stage_lift(Some(&path.with_file_name("gallery-drag-image.png"))),
                "gallery-copied" if f == 70 => gallery.stage_select(2),
                "gallery-copied" if f == 100 => gallery.stage_copied(&ctx, "Copied 2 pictures"),
                "gallery-copy-link" if f + 8 == sc.frames => gallery.stage_copied_link(&ctx),
                // The window's Copy (batch 1129 G2): its picture's menu open; what Copy said over the window.
                "gallery-window-menu" | "gallery-window-copied" if f == 70 => gallery.open_card(&ctx, 0),
                "gallery-window-menu" if f == 110 => gallery.stage_window_menu(&ctx),
                "gallery-window-copied" if f == 110 => gallery.stage_window_copied(&ctx),
                "gallery-video-viewer" if f == 70 => gallery.stage_video_viewer(&ctx, false, orbiters_core::video::FramingGuide::None),
                "gallery-video-viewer-edit" if f == 70 => gallery.stage_video_viewer(&ctx, true, orbiters_core::video::FramingGuide::Ratio9x16),
                _ => {}
            }
            // The layouts and a multi-layer picture, on made-up pictures.
            gallery_layouts::stage(&ctx, gallery, sc.name, f);
            gallery_layouts::hand(&ctx, sc.name, f, &mut input);
            b1215_misc::stage_gallery(gallery, sc.name, f);
            b1299_morph::gallery(gallery, sc.name, f);
            // The other devices' pictures (stream P), on made-up devices.
            device_pictures::stage(&ctx, gallery, sc.name, f);
            b1239_download::stage(&ctx, gallery, sc.name, f);
            // REQUEST21 5: the capture element over made-up pictures.
            photos_capture::stage(&ctx, &mut app, sc.name, f, t);
            let gallery = app.sessions_mut().gallery_mut();
            if let Some(p) = gallery_folders::stage(gallery, sc.name, f, total) {
                input.events.push(Event::PointerMoved(p));
                input.events.push(Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE });
                release = Some(p);
            }
            gallery_assets::stage(&ctx, gallery, sc.name, f, &sc.snapshot.settings.sessions_dir);
            gallery_talk::stage(&ctx, gallery, sc.name, f);
            ui_window::stage_gallery(&ctx, gallery, sc.name, f);
            b1220_desktop_polish::stage_gallery(gallery, sc.name, f, t);
            b1222_desktop_ux_trim::stage_gallery(&ctx, gallery, sc.name, f);
        }
        mac_b1253_vr::stage(&mut app, sc.name, f, t);
        mac_b1268_vr_wifi::stage(&mut app, sc.name, f, t);
        if let Some(p) = mac_video::stage(&ctx, &mut app, sc.name, f, &mut input.events) {
            input.events.push(Event::PointerMoved(p));
            input.events.push(Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE });
            release = Some(p);
        }
        // The photo editor over a picture window, its preview made before each frame.
        if sc.name.starts_with("editor-") {
            editor::stage(&ctx, &mut app, sc.name, f);
        }
        if sc.page == Page::Events || sc.name.starts_with("gallery-community") {
            stage_events(&ctx, &mut app, sc, f);
        }
        // A world card's Share to … or Share publicly, the window growing out of the card (on made-up friends).
        if matches!(sc.name, "world-share-window" | "world-share-public") && !share_staged && f >= 60 && app.worlds_mut().loaded() {
            share_staged = true;
            app.worlds_mut().stage_share_window(&ctx, sc.snapshot.settings.sessions_dir.clone(), sc.name == "world-share-public");
        }
        // Sent to a friend: shown at once among who sees it, the files on their way.
        if sc.name == "world-share-sending" && !share_staged && f >= 60 && app.worlds_mut().loaded() {
            share_staged = true;
            app.worlds_mut().stage_share_as(&ctx, sc.snapshot.settings.sessions_dir.clone(), false, "sending");
        }
        if sc.name == "world-share-mid" && f == sc.frames - 4 {
            app.worlds_mut().stage_share_morph(&ctx, true);
        }
        if sc.name == "world-share-detail" && f == 90 {
            app.worlds_mut().stage_detail_share(&ctx);
        }
        if sc.name == "world-share-open" && f == 45 {
            app.worlds_mut().stage_share_morph(&ctx, false);
        }
        if sc.name == "world-close" && f == 120 {
            app.worlds_mut().close_world();
        }
        if sc.name == "world-viewer-close" && f == 170 {
            app.worlds_mut().close_picture();
        }
        // Home made its menu on the first frame.
        if let (Some(shot), 2) = (sc.home, f) {
            if sc.name == "home-suggest" || sc.name.starts_with("home-feedback") {
                stage_feedback(&ctx, app.home_mut().feedback_mut(), sc.name);
            }
            if let Some(host) = app.home_mut().menu_host() {
                stage_home(host, shot);
                // Batch 1129 D: the avatar known without N4N0, the second result's link copied: its Drop greyed.
                if sc.name.starts_with("home-results-drop-no-n4n0") {
                    let _ = host.press(orbiters_n4n0_core::menu::Target::Copy(1));
                }
                if let Some(answer) = invite_answer(sc.name) {
                    let _ = host.press(orbiters_n4n0_core::menu::Target::InviteMe(0));
                    host.menu.invite_answered(answer);
                }
                // Batch 1201 A: pressed, VRChat not answered yet: the row's button is busy.
                if sc.name == "home-invite-sending" {
                    let _ = host.press(orbiters_n4n0_core::menu::Target::InviteMe(0));
                }
                // VRChat's camera was closed when the picture was asked for.
                if sc.name == "home-photo-camera" {
                    host.menu.notice = Some(orbiters_n4n0::platform::CAMERA_CLOSED.into());
                }
            }
        }
        // An avatar's card opened on the States page (once the page opened on the cards).
        if f == 4 {
            let opened = match sc.name {
                "home-states-avatar" => sc.snapshot.n4n0.states.avatar_id.clone(),
                "home-states-other" => sc.snapshot.n4n0.states.avatars.iter().find(|a| !a.worn).map(|a| a.id.clone()),
                _ => None,
            };
            if let Some(id) = opened {
                app.home_mut().states_mut().open_avatar(&id);
            }
        }
        if f == 1 {
            for (kind, message) in &sc.toasts {
                app.toasts_mut().push(&ctx, *kind, *message);
            }
        }
        if sc.open_detail && sc.world.is_none() && f == 45 && app.sessions_mut().loaded() {
            app.sessions_mut().open_first(&ctx, Rect::from_min_size(pos2(264.0, 160.0), vec2(300.0, 265.0)));
        }
        if let Some(shot) = sc.library {
            if !library_staged && f >= 45 && app.sessions_mut().loaded() {
                library_staged = true;
                let origin = Rect::from_min_size(pos2(264.0, 160.0), vec2(300.0, 265.0));
                match shot {
                    LibraryShot::Storage { confirming } => app.sessions_mut().open_storage(confirming),
                    LibraryShot::Trim { .. } => {
                        app.sessions_mut().open_where(&ctx, origin, |s| s.reconstruction.is_some() && !s.trimmed && s.capture_bytes > 0)
                    }
                    LibraryShot::ViewOnly => app.sessions_mut().open_where(&ctx, origin, |s| s.reconstruction.is_some() && s.trimmed),
                }
            }
            if matches!(shot, LibraryShot::Trim { asking: true }) && f == 120 {
                app.sessions_mut().open_trim(&ctx);
            }
        }
        if let Some(ws) = &sc.world {
            // After the page asked for it (the stand-in controller has no account and answers nothing).
            if f == 20 {
                if let Some(m) = &ws.maps {
                    ctl.set_maps(m.clone());
                }
            }
            if sc.open_detail && !world_opened && f >= 45 && app.worlds_mut().loaded() {
                world_opened = true;
                let visited = crate::worlds::load(&sc.snapshot.settings.sessions_dir);
                let pick = if sc.name == "world-close" {
                    // The first card: it is on screen to land back on.
                    visited.first()
                } else if ws.pictures {
                    visited.iter().max_by_key(|w| w.shots.len())
                } else {
                    visited.iter().max_by_key(|w| (w.reconstructed(), w.sessions.len()))
                };
                if let Some(w) = pick {
                    app.worlds_mut().open_world(&ctx, &w.id, Rect::from_min_size(pos2(264.0, 152.0), vec2(300.0, 169.0)));
                }
            }
            if sc.name == "world-vrc-search" && f == 60 {
                app.worlds_mut().stage_vrc_search(&ctx);
            }
            if f == 110 {
                if ws.select > 0 {
                    // After the two counted as shared.
                    app.worlds_mut().select_some(2, ws.select);
                }
                if let Some(i) = ws.view {
                    app.worlds_mut().view_picture(i);
                }
            }
        }
        let shot = f + 1 == sc.frames;
        let capture = shot || f + run.sequence >= total;
        if capture {
            // What the page still reads (the list, pictures) lands before the shot: a slow disk makes the run
            // longer, not the picture emptier. The frames meanwhile stand at the same time.
            let limit = Instant::now() + Duration::from_secs(if gpu.is_some() { 20 } else { 1 });
            while app.page_busy() && Instant::now() < limit {
                std::thread::sleep(Duration::from_millis(10));
                lay_out(
                    gpu.as_deref_mut(),
                    &ctx,
                    input.clone(),
                    |ui| {
                        app.logic_offline(ui.ctx());
                        app.draw(ui);
                    },
                    false,
                )?;
            }
        }
        let image = lay_out(
            gpu.as_deref_mut(),
            &ctx,
            input,
            |ui| {
                app.logic_offline(ui.ctx());
                app.draw(ui);
                b1310_popup::paint_overlay(ui, sc.name);
                // (Painted by the window itself, over the pages: `App::ui`.)
                orbiters_ui::autoscroll::paint(ui.ctx());
            },
            // (The avatar on Home is lit by the frames before: the last ones are painted too.)
            capture || f + b1252_figure::painted(sc.name) >= sc.frames,
        )?;
        missing.extend(orbiters_ui::front::missing(&ctx).into_iter().map(|layer| format!("{} (frame {f}): {}", sc.name, layer.short_debug_format()))); // i18n: not shown
        // What of the page is neither one of its surfaces nor opaque (appearance.md, "A sweep of the pages").
        if f + 2 == sc.frames {
            orbiters_ui::surface::left_as_they_are();
        }
        if f + 1 == sc.frames {
            for (rect, color) in orbiters_ui::surface::left_as_they_are() {
                println!("scene {}: left as it is: {:.0},{:.0} {:.0}x{:.0} {color:?}", sc.name, rect.left(), rect.top(), rect.width(), rect.height()); // i18n: not shown
            }
            println!("scene {}: the foreground is held: {}", sc.name, orbiters_ui::front::held(&ctx)); // i18n: not shown
            // Batch 1201 D round 4 (owner: a modal "scrolls the elements behind instead"): with a layer holding the
            // foreground, the wheel anywhere in the window goes to it or to what floats over it, never to the page.
            if let Some(holder) = orbiters_ui::front::holder(&ctx) {
                let screen = ctx.content_rect();
                let grid = (0..16).flat_map(|i| (0..10).map(move |j| egui::pos2(screen.left() + (i as f32 + 0.5) * screen.width() / 16.0, screen.top() + (j as f32 + 0.5) * screen.height() / 10.0)));
                let leaks: Vec<egui::Pos2> = grid.filter(|p| ctx.layer_id_at(*p).is_none_or(|l| l.order < holder.order)).collect();
                match leaks.first() {
                    Some(p) => println!("scene {}: the wheel at {p:?} goes under {} to the page", sc.name, holder.short_debug_format()), // i18n: not shown
                    None => println!("scene {}: the wheel stays over {}", sc.name, holder.short_debug_format()), // i18n: not shown
                }
            }
        }
        if let Some(image) = image {
            if f + run.sequence >= total {
                save_png(&path.with_file_name(format!("{}-{f:03}.png", sc.name)), &image)?;
            }
            if shot {
                save_png(path, &image)?;
            }
        }
        // Background jobs (session list, thumbnails) land between frames.
        if gpu.is_some() {
            std::thread::sleep(Duration::from_millis(3));
        }
    }
    Ok(missing)
}

/// A frame of `ui`: drawn (and read back when `capture`) with a `gpu`, else only laid out.
fn lay_out(gpu: Option<&mut Offscreen>, ctx: &egui::Context, input: RawInput, ui: impl FnMut(&mut egui::Ui), capture: bool) -> anyhow::Result<Option<egui::ColorImage>> {
    match gpu {
        Some(gpu) => gpu.frame(ctx, input, ui, capture),
        None => {
            ctx.run_ui(input, ui).textures_delta.clear();
            Ok(None)
        }
    }
}

/// The History page over made-up visits, worlds, pictures, videos and lists, never this computer's: three VRChat runs
/// over the last days (the latest still running), pictures taken in some stays, videos the worlds played (one played
/// where no visit was read, one with no world), YouTube's thumbnails the overlay's samples, the worlds' pictures the
/// launcher's. `videos*`: the Videos filter (`videos-list`: the second list; `videos-picker`: the bookmark picker on the
/// first video); `history-worlds`: Worlds; `history-search`: "shrine" searched; `history-empty`: nothing at all;
/// `history-nothing-found`: a search nothing matches; else All.
fn stage_history(ctx: &egui::Context, app: &mut App, name: &str) {
    use crate::overlay::menu_pages::{sample_rgba, sample_videos};
    use crate::pages::history::Filter;
    use orbiters_core::video_history::{Bookmark, Bookmarks, History};
    use orbiters_core::visited::{self, InstanceVisit, Run, Shot, ShotInfo};
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    const H: u64 = 3600;
    const D: u64 = 86_400;
    // (id, name, the launcher's sample picture).
    let worlds: [(&str, &str, u32); 7] = [
        ("wrld_4cf1a2b3-1111-4c2d-8e3f-5a6b7c8d9e01", "The Black Cat", 1),
        ("wrld_5a3b0008-1a2b-4c3d-8e4f-0a1b2c3d0008", "Movie Night", 2),
        ("wrld_2b7e8f90-2222-4d3e-9f40-6b7c8d9e0f12", "Japan Shrine", 3),
        ("wrld_5d6e7f80-3333-4e4f-a051-7c8d9e0f1a23", "Lakeside Cabin at Dusk", 4),
        ("wrld_6e7f8091-4444-4f50-b162-8d9e0f1a2b34", "Udon Arcade", 5),
        ("wrld_7f8091a2-5555-4061-c273-9e0f1a2b3c45", "Midnight Rooftop Lounge", 6),
        ("wrld_8091a2b3-6666-4172-d384-0f1a2b3c4d56", "Treehouse in the Shade", 7),
    ];
    let id = |i: usize| worlds[i].0;
    let empty = name == "history-empty";
    // The runs: (started, ago), each with its joins (world, instance, ago); the newest run still under way.
    let runs: [(u64, &[(usize, &str, u64)]); 4] = [
        (3 * H + 600, &[(0, "48213~hidden(usr_3f0c1d2e-aaaa-4bbb-8ccc-1d2e3f405162)~region(eu)", 3 * H), (1, "12001~friends(usr_3f0c1d2e-aaaa-4bbb-8ccc-1d2e3f405162)~region(eu)", 2 * H - 900), (2, "77031~region(eu)", 25 * 60)]),
        (D + 2 * H, &[(3, "30318~private(usr_3f0c1d2e-aaaa-4bbb-8ccc-1d2e3f405162)~region(eu)", D + 2 * H - 300), (2, "51122~region(eu)", D + 50 * 60), (4, "90210~group(grp_0a1b2c3d-7777-4283-e495-1a2b3c4d5e67)~groupAccessType(public)~region(use)", D - 20 * 60)]),
        (3 * D + 5 * H, &[(5, "60606~friends(usr_3f0c1d2e-aaaa-4bbb-8ccc-1d2e3f405162)~region(jp)", 3 * D + 5 * H - 200), (0, "11447~region(eu)", 3 * D + 3 * H)]),
        (6 * D + 4 * H, &[(6, "20404~region(eu)", 6 * D + 4 * H - 120), (1, "45120~hidden(usr_3f0c1d2e-aaaa-4bbb-8ccc-1d2e3f405162)~region(eu)", 6 * D + 2 * H)]),
    ];
    let mut visits = visited::History::default();
    if !empty {
        for (started, joins) in runs.iter().rev() {
            let mut run = Run { log: format!("output_log_{}.txt", now - started), started: now - started, joins: Vec::new() };
            for (w, instance, ago) in joins.iter() {
                visits.record(id(*w), now - ago);
                visits.record_instance(id(*w), instance, now - ago);
                run.joins.push(InstanceVisit { world_id: id(*w).into(), instance: (*instance).into(), at: now - ago });
            }
            visits.runs.push(run);
        }
        // Older visits, from before VRChat's runs were kept: no instance, an end only when the next join came soon.
        for (w, ago) in [(3, 9 * D + 3 * H), (0, 9 * D + 2 * H), (2, 12 * D + 5 * H), (6, 40 * D)] {
            visits.record(id(w), now - ago);
        }
        for (w, name, _) in &worlds {
            if let Some(v) = visits.worlds.get_mut(*w) {
                v.name = Some(name.to_string());
            }
        }
    }
    // Pictures taken during some stays (ago), the newest first in each world as the worlds list has them.
    let taken: [(usize, &[u64]); 4] = [(0, &[2 * H + 40 * 60, 2 * H + 35 * 60]), (3, &[D + 2 * H - 1500, D + H + 40 * 60, D + H + 30 * 60, D + H + 25 * 60, D + H + 20 * 60]), (2, &[D + 30 * 60]), (5, &[3 * D + 4 * H])];
    let mut staged = Vec::new();
    let texture = |ctx: &egui::Context, key: &str, n: u32| ctx.load_texture(format!("history-{key}"), launcher::picture(&format!("sample://world/{n}")), egui::TextureOptions::LINEAR);
    let mut listed = Vec::new();
    for (k, (w, name, n)) in worlds.iter().enumerate() {
        let Some(seen) = visits.worlds.get(*w) else { continue };
        let mut shots = Vec::new();
        for (s, ago) in taken.iter().filter(|(i, _)| *i == k).flat_map(|(_, a)| a.iter()).enumerate() {
            let path = std::path::PathBuf::from(format!("C:/Users/Tester/Pictures/VRChat/2026-12/VRChat_{k}_{s}_1920x1080.png"));
            staged.push((path.to_string_lossy().to_string(), texture(ctx, &format!("{k}-{s}"), 10 + (k as u32) * 7 + s as u32)));
            let info = ShotInfo { world_id: Some(w.to_string()), world_name: Some(name.to_string()), taken: now - ago, width: 1920, height: 1080, ..Default::default() };
            shots.push(Shot { path, size: 2_400_000, info, sha256: None, clean_sha256: None });
        }
        staged.push((w.to_string(), texture(ctx, w, *n)));
        listed.push(crate::worlds::VisitedWorld {
            id: w.to_string(),
            name: name.to_string(),
            last: seen.last().unwrap_or(0).max(shots.first().map_or(0, |s| s.info.taken)),
            visits: seen.visits.len(),
            shots,
            layers: Default::default(),
            sessions: Vec::new(),
        });
    }
    let samples = sample_videos();
    let mut history = History::default();
    let yt = |i: usize| format!("https://www.youtube.com/watch?v={}", samples[i].id);
    // (url, ago, world): played in the stays above, one where no visit was read, one with no world.
    let plays: Vec<(String, u64, Option<usize>)> = vec![
        ("https://stream.vrcdn.live/live/clubnight.live.ts".into(), 2 * H + 50 * 60, Some(0)),
        (yt(0), 90 * 60, Some(1)),
        (yt(3), 50 * 60, Some(1)),
        (yt(4), 15 * 60, Some(2)),
        (yt(1), D + 40 * 60, Some(2)),
        (yt(2), D + 30 * 60, Some(2)),
        ("https://vimeo.com/76979871".into(), 5 * D, None),
        ("https://www.youtube.com/watch?v=sample-trailer".into(), 6 * D + H, Some(1)),
        ("https://soundcloud.com/lofi-sessions/rain-on-the-window".into(), 15 * D, Some(3)),
    ];
    if !empty {
        for (url, ago, world) in &plays {
            history.record(url, now - ago, world.map(id), world.map(|w| worlds[w].1));
        }
        for (i, v) in samples.iter().enumerate() {
            history.set_title(&yt(i), Some((v.title.clone(), v.channel.clone())));
        }
        history.set_title("https://www.youtube.com/watch?v=sample-trailer", Some(("Starlight Express - Official Trailer".into(), "Nebula Pictures".into())));
    }
    let mut bookmarks = Bookmarks::default();
    let mark = |url: String, ago: u64| Bookmark { url, added: now - ago, ..Default::default() };
    let favourites = bookmarks.create("Favourites");
    bookmarks.add(&favourites, mark(yt(3), 2 * 86_400));
    bookmarks.add(&favourites, mark(yt(1), 3600));
    let movies = bookmarks.create("Movie night");
    bookmarks.add(&movies, mark("https://vimeo.com/76979871".into(), 8 * 86_400));
    bookmarks.add(&movies, mark(yt(0), 600));
    bookmarks.create("Study");
    let pictures = (0..samples.len())
        .map(|i| {
            let (w, h, rgba) = sample_rgba(i);
            let image = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
            (samples[i].id.clone(), ctx.load_texture(format!("video-{i}"), image, egui::TextureOptions::LINEAR))
        })
        .collect();
    let list = (name == "videos-list").then_some(1);
    if empty {
        bookmarks = Bookmarks::default();
    }
    app.videos_mut().stand_in(history, bookmarks, list, false, pictures);
    let filter = match name {
        _ if name.starts_with("videos") => Filter::Videos,
        "history-worlds" => Filter::Worlds,
        _ => Filter::All,
    };
    let query = match name {
        "history-search" => "shrine",
        "history-nothing-found" => "zeppelin",
        _ => "",
    };
    app.history_mut().stand_in(visits, listed, staged, filter, query, name == "videos-picker");
}

/// Home with one of its features' pages open: YouTube with the overlay's sample suggestions or results (their
/// thumbnails too, nothing fetched) or as it opens; calls, the music and the light as the snapshot and the stand-in
/// music say.
/// REQUEST20 4's pictures of Invite me's answers (made-up instances, nothing sent).
const INVITE_SHOTS: [&str; 7] = ["home-invite-sending", "home-invite-sent", "home-invite-closed", "home-invite-full", "home-invite-rate", "home-invite-expired", "home-invite-orbiters"];

/// The answer each of [`INVITE_SHOTS`] shows, in the words the app gives it.
fn invite_answer(name: &str) -> Option<orbiters_n4n0_core::menu::InviteAnswer> {
    use orbiters_n4n0_core::menu::InviteAnswer;
    let failed = |m: &'static str| InviteAnswer::Failed { message: orbiters_i18n::tr(m).into() };
    Some(match name {
        "home-invite-sent" => InviteAnswer::Sent,
        "home-invite-closed" => failed("This instance has closed: VRChat cannot invite you there."),
        "home-invite-full" => failed("This instance is full right now: try later or pick another."),
        "home-invite-rate" => InviteAnswer::Failed { message: orbiters_core::vrchat_api::Error::RateLimited(std::time::Duration::from_secs(30)).to_string() },
        "home-invite-expired" => InviteAnswer::NeedsVrchat { message: orbiters_core::vrchat_api::Error::Unauthorized.to_string() },
        "home-invite-orbiters" => InviteAnswer::NeedsVrchat {
            message: orbiters_i18n::tr!("Connect your VRChat account here and the invite comes from it. Orbiters' account could not invite you: {reason}", reason = "VRChat refused this invite. The instance may have closed."),
        },
        _ => return None,
    })
}

/// What a made-up member sent the Orbiters team, and the conversation about the first.
pub(crate) fn sample_feedback() -> (orbiters_core::feedback::mine::Page, orbiters_core::feedback::mine::Talk) {
    use orbiters_core::feedback::{mine::*, Kind};
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let ago = |hours: u64| now - hours * 3600 - 60;
    let item = |id: u64, kind: Kind, text: &str, hours: u64| Item {
        id, kind, choice: None, text: text.into(), status: Status::New, done_version: None, public: kind == Kind::Idea,
        public_url: (kind == Kind::Idea).then(|| "https://orbiters.cc/proposals/1".into()), withdrawn: false, has_picture: false, has_report: false,
        created_at: ago(hours), changed_at: ago(hours), answered: false, unread: false,
    };
    // i18n: not shown (what a person wrote, in the pictures)
    let idea = Item { status: Status::Planned, has_picture: true, answered: true, unread: true, changed_at: ago(2), ..item(41, Kind::Idea, "A bigger clock on the watch: I can't read it when my arm is down.", 50) };
    let problem = Item { choice: Some("menu_wrong".into()), status: Status::Done, done_version: Some("0.3.18".into()), has_report: true, answered: true, ..item(38, Kind::Problem, "", 200) };
    let items = vec![idea.clone(), problem, item(35, Kind::Feedback, "The wheel feels right now. Thank you!", 400)];
    let message = |id: u64, from: From, text: &str, hours: u64| Message { id, from, text: text.into(), status: Status::New, done_version: None, created_at: ago(hours) };
    let messages = vec![
        message(901, From::Team, "Would twice the size be enough, or do you need it on the other arm too?", 26),
        message(902, From::You, "Twice the size is enough.", 25),
        Message { status: Status::Planned, ..message(913, From::Status, "", 3) },
        message(914, From::Team, "It's on our list: the watch gets a size of its own in Settings.", 2),
    ];
    (Page { items, more: true }, Talk { item: idea, messages })
}

/// Tell the Orbiters team as `name` shows it: on today's Orbiters (`home-suggest`), and where its own place is open.
fn stage_feedback(ctx: &egui::Context, page: &mut crate::pages::home::feedback::State, name: &str) {
    use crate::problem_report::What;
    use orbiters_core::feedback::{Kind, Went};
    let lines = [
        ("2026-12-24T14:28:12Z", "window: the page Home opened"),
        ("2026-12-24T14:28:40Z", "overlay: the menus around VRChat started on the desktop"),
        ("2026-12-24T14:29:03Z", "capture: VRChat's stream camera, 1920x1080"),
        ("2026-12-24T14:29:31Z", "overlay: the wheel opened"),
        ("2026-12-24T14:29:33Z", "window: the page Settings opened"),
    ];
    let signed_out = name == "home-feedback-signed-out";
    page.stage((!signed_out).then_some("production/1"), name != "home-suggest" && !signed_out, &lines);
    let idea = "A bigger clock on the watch: I can't read it when my arm is down."; // i18n: not shown (what a person wrote, in the pictures)
    match name {
        "home-feedback-idea" => page.stage_words(Kind::Idea, None, idea, false),
        "home-feedback-private" => page.stage_words(Kind::Idea, None, idea, true),
        "home-feedback-signed-out" => page.stage_words(Kind::Idea, None, idea, false),
        "home-feedback-problem" | "home-feedback-lines" => {
            page.stage_words(Kind::Problem, Some(What::Menu), "", false);
            page.stage_picture(ctx, image::RgbaImage::from_fn(1280, 720, |x, y| {
                let near = (x as f32 - 860.0).hypot(y as f32 - 300.0) < 130.0;
                if near { image::Rgba([250, 204, 120, 255]) } else { image::Rgba([(40 + y / 8) as u8, (60 + x / 16) as u8, 130, 255]) }
            }));
            page.stage_reading();
        }
        "home-feedback-unreached" => {
            page.stage_words(Kind::Feedback, None, idea, false);
            page.stage_went(Went::Unreached);
        }
        "home-feedback-mine" | "home-feedback-talk" | "home-feedback-talk-end" => {
            let (list, talk) = sample_feedback();
            page.stage_mine(list, (name != "home-feedback-mine").then_some(talk));
        }
        "home-feedback-sent" => page.stage_went(Went::Sent { picture: None, url: Some("https://orbiters.cc/proposals/1".into()) }),
        _ => {}
    }
}

fn stage_home(host: &mut crate::menu_host::MenuHost, HomeShot { page, samples }: HomeShot) {
    use crate::overlay::menu_pages::{sample_rgba, sample_suggestions, sample_videos};
    use orbiters_n4n0_core::menu::{Effect, Target};
    // Where a card can be dropped: a browser plays one of the sample results, found on YouTube (Home's music card copies
    // its link; the music page shows it copied, offering Drop).
    if samples && host.menu.can_drop && matches!(page, MenuPage::Home | MenuPage::Music) {
        let video = &sample_videos()[3];
        let (w, h, rgba) = sample_rgba(3);
        host.put_picture(&video.id, egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba));
        host.menu.media = Some(orbiters_n4n0_core::menu::Media {
            title: video.title.clone(),
            artist: video.channel.clone(),
            app: "Chrome".into(),
            playing: true,
            can_play_pause: true,
            can_next: true,
            // YouTube's page takes a position (its "seekto"), as Chrome tells Windows.
            can_seek: true,
            position: Some(1274),
            duration: Some(3674),
            art: Some(video.id.clone()),
            video: Some(video.id.clone()),
            ..Default::default()
        });
        if page == MenuPage::Music {
            let _ = host.press(Target::Music);
            let _ = host.press(Target::CopyPlaying);
            return;
        }
    }
    let open = match page {
        MenuPage::Home => return,
        MenuPage::Search | MenuPage::Results => Target::YouTube,
        MenuPage::Call => Target::Call,
        // The window shares captures in Photos & captures: its 3D picture page stands for the menu's sharing pages.
        MenuPage::Photo | MenuPage::History | MenuPage::ShareTo | MenuPage::Explicit => Target::Photo,
        MenuPage::Music => Target::Music,
        MenuPage::Light => Target::Light,
        MenuPage::States | MenuPage::NewState => Target::States,
        MenuPage::Tracking => Target::Tracking,
        MenuPage::Suggest | MenuPage::Type => Target::Suggest,
        MenuPage::Qr => Target::Qr,
        MenuPage::Instances | MenuPage::AddFriend => Target::Instances,
        MenuPage::Feedback | MenuPage::FeedbackLabels | MenuPage::Comments => Target::WorldFeedback,
        MenuPage::Card | MenuPage::More | MenuPage::Mirror => return,
    };
    let _ = host.press(open);
    if !samples {
        return;
    }
    match page {
        // The sample player's instances (never this computer's), and Orbiters asking to be added as a friend first.
        MenuPage::Instances | MenuPage::AddFriend => {
            use orbiters_n4n0_core::menu::{InviteAccount, InviteAnswer};
            host.menu.set_instances(crate::overlay::menu_pages::sample_instances(), true, "");
            if page == MenuPage::AddFriend {
                let _ = host.press(Target::InviteMe(0));
                let account = InviteAccount { name: "Orbiters".into(), link: "https://vrchat.com/home/user/usr_0c5b8f2e-3a41-4d7c-9e2b-5f6a7b8c9d0e".into() };
                host.menu.invite_answered(InviteAnswer::NeedsFriend {
                    account,
                    message: "Add Orbiters' VRChat account as a friend on VRChat first, then try again.".into(),
                });
            }
        }
        MenuPage::Search => {
            if let Some(Effect::Suggest { id, text }) = host.menu.set_query("lofi hi").into_iter().next() {
                host.menu.suggestions_arrived(id, &text, sample_suggestions());
            }
        }
        MenuPage::Results => {
            if let Some(Effect::Search { id, .. }) = host.menu.search_for("lofi hip hop").into_iter().next() {
                let videos = sample_videos();
                for (i, video) in videos.iter().enumerate() {
                    let (w, h, rgba) = sample_rgba(i);
                    host.put_picture(&video.id, egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba));
                }
                let _ = host.menu.results_arrived(id, orbiters_n4n0_core::youtube::Results { videos, continuation: Some("next".into()) }, false);
                // Where a card can be dropped: the second result's link copied, its row offering Drop.
                if host.menu.can_drop {
                    let _ = host.press(Target::Copy(1));
                }
            }
        }
        _ => {}
    }
}

/// An offscreen run in real time for the end-to-end flows: a frame about every 16 ms, presses on controls found by
/// their labels, and waits on what the app or the controller shows, each with a time limit.
struct Run<'a> {
    /// What paints the frames shot: the GPU offscreen, or without one ([`Run::cpu`]) the VR overlay's CPU painter
    /// (orbiters_ui::software), which skips paint callbacks (the 3D view's splats) and needs no GPU at all.
    gpu: Option<&'a mut Offscreen>,
    cpu: Option<orbiters_ui::software::Software>,
    ctx: egui::Context,
    app: App,
    scale: f32,
    start: Instant,
    /// The time its frames are told instead of the clock's, a 60th of a second on with each: a film's movements are then as the app's at 60 a
    /// second, however long a frame takes to keep.
    stepped: Option<f64>,
    /// A press of the last frame, let go of in this one.
    release: Option<Pos2>,
    /// Pause between frames (longer while a reconstruction trains).
    pace: Duration,
    /// The window's size in points.
    size: Vec2,
}

impl<'a> Run<'a> {
    fn new(gpu: &'a mut Offscreen, backend: Ctl, scale: f32) -> Self {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        widgets::watch_controls();
        backend.attach(&ctx);
        let mut app = App::offline(backend);
        Self { gpu: Some(gpu), cpu: None, ctx, app, scale, start: Instant::now(), stepped: None, release: None, pace: Duration::from_millis(16), size: vec2(1280.0, 820.0) }
    }

    /// A run painted on the CPU: no GPU, no 3D view.
    fn cpu(backend: Ctl, scale: f32) -> Run<'static> {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        widgets::watch_controls();
        backend.attach(&ctx);
        let mut app = App::offline(backend);
        let painter = orbiters_ui::software::Software::new((1280.0 * scale).round() as u32, (820.0 * scale).round() as u32);
        Run { gpu: None, cpu: Some(painter), ctx, app, scale, start: Instant::now(), stepped: None, release: None, pace: Duration::from_millis(16), size: vec2(1280.0, 820.0) }
    }

    fn time(&self) -> f64 {
        self.stepped.unwrap_or_else(|| self.start.elapsed().as_secs_f64())
    }

    /// One frame with `events` (and the release of last frame's press); its picture when `capture`.
    fn frame(&mut self, mut events: Vec<Event>, capture: bool) -> anyhow::Result<Option<egui::ColorImage>> {
        let t = self.time();
        self.stepped = self.stepped.map(|t| t + 1.0 / 60.0);
        // The keys held with a press are held in its frame.
        let held = events.iter().rev().find_map(|e| match e { Event::PointerButton { modifiers, .. } | Event::Key { modifiers, .. } => Some(*modifiers), _ => None }).unwrap_or_default();
        if held != self.ctx.input(|i| i.modifiers) {
            events.insert(0, Event::ModifiersChanged(held));
        }
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), time: Some(t), ..Default::default() };
        input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(self.scale), focused: Some(true), ..Default::default() });
        if let Some(p) = self.release.take() {
            events.insert(0, Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() });
        }
        input.events = events;
        let app = &mut self.app;
        let run_ui = |ui: &mut egui::Ui| {
            app.logic_offline(ui.ctx());
            app.draw(ui);
        };
        let image = match (self.gpu.as_mut(), self.cpu.as_mut()) {
            (Some(gpu), _) => gpu.frame(&self.ctx, input, run_ui, capture)?,
            (None, Some(sw)) => {
                let mut full = self.ctx.run_ui(input, run_ui);
                sw.set_textures(&mut full.textures_delta);
                let ppp = full.pixels_per_point;
                let image = capture.then(|| {
                    let (w, h) = sw.size();
                    let pixels = sw.paint(&self.ctx.tessellate(full.shapes, ppp), ppp, egui::Color32::BLACK);
                    egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], pixels)
                });
                sw.free_textures(&mut full.textures_delta);
                image
            }
            (None, None) => unreachable!("a run paints on the GPU or the CPU"),
        };
        std::thread::sleep(self.pace);
        Ok(image)
    }

    /// Frames until `done` says so, checked after each; fails after `timeout` seconds, naming what was awaited.
    fn until(&mut self, what: &str, timeout: f64, mut done: impl FnMut(&mut Self) -> bool) -> anyhow::Result<()> {
        let limit = self.time() + timeout;
        loop {
            self.frame(Vec::new(), false)?;
            if done(self) {
                return Ok(());
            }
            anyhow::ensure!(self.time() < limit, "waited {timeout} s for {what}");
        }
    }

    /// Frames for `seconds` (an animation settling before a shot).
    fn wait(&mut self, seconds: f64) -> anyhow::Result<()> {
        let end = self.time() + seconds;
        self.until("a pause", seconds + 10.0, |run| run.time() >= end)
    }

    /// Waits for the control labelled `label` to be drawn, to take clicks and to stand still for a few frames (its
    /// entrance or a morph over), then presses it at its centre and lets go on the next frame.
    fn click(&mut self, label: &str, timeout: f64) -> anyhow::Result<()> {
        let (mut last, mut still) = (None::<Rect>, 0);
        self.until(&format!("the {label:?} control"), timeout, |run| match widgets::control(&run.ctx, label) {
            Some((rect, true)) => {
                still = if last == Some(rect) { still + 1 } else { 0 };
                last = Some(rect);
                still >= 5
            }
            _ => {
                (last, still) = (None, 0);
                false
            }
        })?;
        let p = last.map(|r| r.center()).unwrap_or_default();
        let press = Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() };
        self.frame(vec![Event::PointerMoved(p), press], false)?;
        self.release = Some(p);
        self.frame(Vec::new(), false)?;
        Ok(())
    }

    fn shoot(&mut self, out: &Path, name: &str) -> anyhow::Result<()> {
        let image = self.frame(Vec::new(), true)?.context("the frame gave no picture")?;
        let path = out.join(format!("{name}.png"));
        save_png(&path, &image)?;
        println!("{}", path.display());
        Ok(())
    }
}

/// `--only e2e`: a real test-pattern recording through the capture worker, driven by synthetic clicks in real time
/// (Test pattern, then the record button to stop). Writes `e2e-recording.png` and `e2e-saved.png`; the session
/// lands in the sessions folder.
fn e2e(gpu: &mut Offscreen, out: &std::path::Path, settings: &Settings, scale: f32) -> anyhow::Result<()> {
    let ctl = Controller::new(settings.clone());
    let backend: Ctl = std::sync::Arc::new(Local::new(ctl.clone()));
    let vrchat = StandInVrchat::start(&ctl)?;
    let before = controller::list_sessions(&settings.sessions_dir).len();
    let mut run = Run::new(gpu, backend, scale);
    // The window opens on Home: recording is in Photos & captures, its capture element open (REQUEST21 5).
    let t = run.time();
    run.app.open_capture(crate::pages::capture::Part::Actions, t);
    run.click("Test pattern", 20.0)?;
    run.until("the test pattern to record", 30.0, |_| {
        let v = ctl.view();
        v.capture.state == CaptureState::Recording && v.capture.stats.as_ref().is_some_and(|s| s.frames > 0)
    })?;
    // A second into the recording the stand-in VRChat sends for three seconds.
    vrchat.send_from(run.time() + 1.0);
    run.until("the stand-in VRChat's parameters", 20.0, |run| {
        let t = run.time();
        vrchat.tick(t);
        vrchat.finished(t)
    })?;
    run.wait(0.5)?;
    run.shoot(out, "e2e-recording")?;
    run.click(orbiters_ui::record::LABEL, 10.0)?;
    let mut listed = 0.0;
    run.until("the saved session", 60.0, |run| {
        // The library is walked twice a second at most, once the capture is over.
        if ctl.view().capture.state != CaptureState::Idle || run.time() - listed < 0.5 {
            return false;
        }
        listed = run.time();
        controller::list_sessions(&settings.sessions_dir).len() > before
    })?;
    // The "Session saved" toast comes in.
    run.wait(0.8)?;
    run.shoot(out, "e2e-saved")?;
    let after = controller::list_sessions(&settings.sessions_dir);
    println!("sessions: {before} before, {} after", after.len());
    if let Some(s) = after.first() {
        let st = &s.manifest.stats;
        println!(
            "newest: {} ({} frames, {} strips decoded, {} keyframes, {} depth frames, {} skeleton frames)",
            s.dir.display(),
            st.frames,
            st.strip_ok,
            st.keyframes,
            st.depth_frames,
            s.manifest.performance.skeleton_frames
        );
        vrchat.check(&s.dir, s.manifest.performance.parameter_changes)?;
    }
    ctl.shutdown();
    Ok(())
}

/// The 3D view of the newest session's splats (`--only splats-3d`): as it opens, then after an orbit drag.
fn splats_3d(gpu: &mut Offscreen, out: &std::path::Path, settings: &Settings, scale: f32) -> anyhow::Result<()> {
    let ctl = Controller::new(settings.clone());
    let sessions = controller::list_sessions(&settings.sessions_dir);
    ctl.set_snapshot(idle_snapshot(settings, &sessions));
    let backend: Ctl = std::sync::Arc::new(Local::new(ctl));
    let handles = crate::gpu::Handles::of_offscreen(gpu);
    let mut run = Run::new(gpu, backend, scale);
    run.app.set_gpu(handles.clone());
    let t = run.time();
    run.app.set_page(Page::Sessions, t);
    run.until("the session list", 30.0, |run| run.app.sessions_mut().loaded())?;
    let ctx = run.ctx.clone();
    run.app.sessions_mut().open_first(&ctx, Rect::from_min_size(pos2(264.0, 160.0), vec2(300.0, 265.0)));
    anyhow::ensure!(run.app.sessions_mut().open_dir().is_some(), "no session in {}", settings.sessions_dir.display());
    // The detail opens, then the 3D view over it.
    run.wait(1.0)?;
    run.app.sessions_mut().open_viewer(&ctx, &handles, false);
    run.until("the 3D view's splats", 120.0, |run| run.app.sessions_mut().viewer_loaded())?;
    run.wait(0.6)?;
    run.shoot(out, "splats-3d")?;
    // Drag right and a little up across half a second, then shoot again.
    let centre = pos2(640.0, 450.0);
    let press = Event::PointerButton { pos: centre, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() };
    run.frame(vec![Event::PointerMoved(centre), press], false)?;
    let from = run.time();
    loop {
        let d = run.time() - from;
        let p = centre + vec2(260.0, -80.0) * (d / 0.5).min(1.0) as f32;
        run.frame(vec![Event::PointerMoved(p)], false)?;
        if d > 0.55 {
            run.frame(vec![Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() }], false)?;
            break;
        }
    }
    run.wait(1.4)?;
    run.shoot(out, "splats-3d-orbit")?;
    // What the keyframes saw poorly, faded, then hazed, from the recorded view again: the control shows where the PLY
    // says what they saw.
    run.click("Recorded view", 3.0)?;
    run.wait(0.8)?;
    for (label, name) in [("Fade", "splats-3d-fade"), ("Haze", "splats-3d-haze"), ("Fog", "splats-3d-fog"), ("Crop", "splats-3d-crop")] {
        if run.click(label, 3.0).is_err() {
            break;
        }
        run.wait(0.8)?;
        run.shoot(out, name)?;
    }
    Ok(())
}

/// End to end on the newest session of `--sessions`: opens its detail, presses Reconstruct (the real worker
/// replaces its `reconstruction/` folder) and shoots the progress and the result.
fn e2e_reconstruct(gpu: &mut Offscreen, out: &std::path::Path, settings: &Settings, scale: f32) -> anyhow::Result<()> {
    use orbiters_core::reconstruction::Stage;
    let ctl = Controller::new(settings.clone());
    let backend: Ctl = std::sync::Arc::new(Local::new(ctl.clone()));
    let mut run = Run::new(gpu, backend, scale);
    let t = run.time();
    run.app.set_page(Page::Sessions, t);
    run.until("the session list", 30.0, |run| run.app.sessions_mut().loaded())?;
    let ctx = run.ctx.clone();
    run.app.sessions_mut().open_first(&ctx, Rect::from_min_size(pos2(264.0, 160.0), vec2(300.0, 265.0)));
    let dir = run.app.sessions_mut().open_dir().with_context(|| format!("no session in {}", settings.sessions_dir.display()))?;
    let before = run.app.sessions_mut().reconstruction_of(&dir);
    // Its button, once the detail has opened and stands still.
    let label = if before.is_some() { "Reconstruct again" } else { "Reconstruct" };
    run.click(label, 20.0)?;
    if run.until("the reconstruction to start", 15.0, |_| ctl.view().reconstruction.is_some()).is_err() {
        anyhow::bail!("pressing {label} started nothing: {:?}", ctl.take_notices());
    }
    // Light while the worker trains.
    run.pace = Duration::from_millis(100);
    run.until("training under way", 600.0, |_| ctl.view().reconstruction.as_ref().is_some_and(|j| j.stage == Stage::Training && j.progress >= 0.1))?;
    run.shoot(out, "e2e-reconstructing")?;
    run.until("the reconstruction to finish", 900.0, |_| ctl.view().reconstruction.is_none())?;
    run.pace = Duration::from_millis(16);
    // The library reloads with the new report, and the detail shows its preview.
    run.until("the new splats in the session's detail", 60.0, |run| {
        let now = run.app.sessions_mut().reconstruction_of(&dir);
        now.is_some() && now != before
    })?;
    run.wait(1.0)?;
    run.shoot(out, "e2e-reconstructed")?;
    for n in ctl.take_notices() {
        println!("notice: {n:?}");
    }
    ctl.shutdown();
    Ok(())
}

/// `--only e2e-cleanup`: freeing space through the interface, on a throwaway library (`--sessions` under the temporary
/// folder: this deletes for good). Keeps only the 3D view of one reconstructed session from its detail, then frees the
/// rest at once from the storage popover, the captures without a 3D view included; shoots each step and checks the
/// folders after.
fn e2e_cleanup(gpu: &mut Offscreen, out: &std::path::Path, settings: &Settings, scale: f32) -> anyhow::Result<()> {
    let library = settings.sessions_dir.canonicalize().context("--sessions <throwaway library>")?;
    anyhow::ensure!(
        library.starts_with(std::env::temp_dir().canonicalize()?),
        "e2e-cleanup deletes for good: give it a throwaway library under {}",
        std::env::temp_dir().display()
    );
    let before = controller::list_sessions(&settings.sessions_dir);
    let ctl = Controller::new(settings.clone());
    ctl.set_snapshot(idle_snapshot(settings, &before));
    let backend: Ctl = std::sync::Arc::new(Local::new(ctl.clone()));
    let mut run = Run::new(gpu, backend, scale);
    let t = run.time();
    run.app.set_page(Page::Sessions, t);
    run.until("the session list", 30.0, |run| run.app.sessions_mut().loaded())?;
    let ctx = run.ctx.clone();
    // One session from its detail.
    let one =
        before.iter().find(|s| s.reconstruction.is_some() && !s.trimmed && s.capture_bytes > 0).context("no reconstructed session with capture files")?.clone();
    run.app.sessions_mut().open_where(&ctx, Rect::from_min_size(pos2(264.0, 160.0), vec2(300.0, 265.0)), |s| s.dir == one.dir);
    run.click("Keep only the 3D view", 20.0)?;
    // The dialog once it knows what would go: the gallery's own jobs need not have ended.
    let delete = format!("Delete {}", orbiters_ui::format::bytes(one.capture_bytes as f64));
    run.until("what would go", 20.0, |run| orbiters_ui::widgets::control(&run.ctx, &delete).is_some())?;
    run.wait(0.6)?;
    run.shoot(out, "e2e-trim-asking")?;
    run.click(&format!("Delete {}", orbiters_ui::format::bytes(one.capture_bytes as f64)), 10.0)?;
    run.until("the capture files to go", 60.0, |_| ctl.view().cleanup.is_none() && orbiters_core::cleanup::trimmed(&one.dir))?;
    run.wait(1.2)?;
    run.shoot(out, "e2e-trim-done")?;
    // The rest at once, the captures without a 3D view too.
    run.frame(vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }], false)?;
    run.wait(0.8)?;
    let now = controller::list_sessions(&settings.sessions_dir);
    let overview = crate::pages::storage::overview(&now, &ctl.view());
    run.app.sessions_mut().open_storage(true);
    run.wait(0.6)?;
    run.shoot(out, "e2e-cleanup-confirm")?;
    run.click(&format!("Delete {}", orbiters_ui::format::bytes((overview.trim_bytes + overview.unviewed_bytes) as f64)), 10.0)?;
    run.shoot(out, "e2e-cleanup-running")?;
    run.until("the clean-up to end", 120.0, |_| ctl.view().cleanup.is_none())?;
    run.wait(1.5)?;
    run.shoot(out, "e2e-cleanup-done")?;
    let after = controller::list_sessions(&settings.sessions_dir);
    for n in ctl.take_notices() {
        println!("notice: {n:?}");
    }
    let freed: u64 = before.iter().map(|s| s.size_bytes).sum::<u64>() - after.iter().map(|s| s.size_bytes).sum::<u64>();
    println!("sessions: {} before, {} after; {} freed", before.len(), after.len(), orbiters_ui::format::bytes(freed as f64));
    for s in &after {
        anyhow::ensure!(s.reconstruction.is_some() && s.trimmed && s.capture_bytes == 0, "{} still has capture files", s.dir.display());
        anyhow::ensure!(orbiters_core::cleanup::has_view(&s.dir), "{} lost its 3D view", s.dir.display());
    }
    anyhow::ensure!(after.len() == before.iter().filter(|s| s.reconstruction.is_some()).count(), "the captures without a 3D view are gone");
    ctl.shutdown();
    Ok(())
}

/// What VRChat would do for the e2e run: an OSCQuery tree with current values (read once, when recording starts)
/// and parameter changes sent to the app's OSC port while it records.
struct StandInVrchat {
    socket: std::net::UdpSocket,
    port: u16,
    sent: std::cell::Cell<u32>,
    /// When it starts sending (once the recording runs).
    from: std::cell::Cell<Option<f64>>,
}

/// How long the stand-in VRChat sends parameters.
const SEND_FOR: f64 = 3.0;

impl StandInVrchat {
    fn start(ctl: &controller::Shared) -> anyhow::Result<Self> {
        use std::io::{Read, Write};
        ctl.start_osc_with(false);
        let port = ctl.view().osc.port.context("OSC did not start")?;
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        ctl.with_osc(|o| o.set_vrchat_query(Some(addr)));
        std::thread::spawn(move || {
            let tree = serde_json::json!({ "FULL_PATH": "/avatar", "ACCESS": 0, "CONTENTS": {
                "change": { "FULL_PATH": "/avatar/change", "TYPE": "s", "ACCESS": 3, "VALUE": ["avtr_e2e"] },
                "parameters": { "FULL_PATH": "/avatar/parameters", "ACCESS": 0, "CONTENTS": {
                    "Viseme": { "FULL_PATH": "/avatar/parameters/Viseme", "TYPE": "i", "ACCESS": 1, "VALUE": [7] },
                    "Toggle": { "FULL_PATH": "/avatar/parameters/Toggle", "TYPE": "T", "ACCESS": 3, "VALUE": [true] }
                } }
            } })
            .to_string();
            for stream in listener.incoming().flatten() {
                let mut s = stream;
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf);
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{tree}", tree.len()).as_bytes());
            }
        });
        Ok(Self { socket: std::net::UdpSocket::bind("127.0.0.1:0")?, port, sent: std::cell::Cell::new(0), from: std::cell::Cell::new(None) })
    }

    /// Sends for [`SEND_FOR`] seconds from `t` on.
    fn send_from(&self, t: f64) {
        self.from.set(Some(t));
    }

    fn finished(&self, t: f64) -> bool {
        self.from.get().is_some_and(|from| t >= from + SEND_FOR)
    }

    /// While it sends: a jaw opening and closing every frame, and a head pose every 4th.
    fn tick(&self, t: f64) {
        use rosc::{OscMessage, OscPacket, OscType};
        if !self.from.get().is_some_and(|from| (from..from + SEND_FOR).contains(&t)) {
            return;
        }
        let n = self.sent.get();
        self.sent.set(n + 1);
        let send = |addr: &str, args: Vec<OscType>| {
            let packet = OscPacket::Message(OscMessage { addr: addr.into(), args });
            let _ = self.socket.send_to(&rosc::encoder::encode(&packet).unwrap(), ("127.0.0.1", self.port));
        };
        send("/avatar/parameters/v2/JawOpen", vec![OscType::Float((t * 3.0).sin().abs() as f32)]);
        if n.is_multiple_of(4) {
            let pose: [f32; 6] = [0.1, 1.6, 0.2, 0.0, (t * 10.0) as f32, 0.0];
            send("/tracking/vrsystem/head/pose", pose.iter().map(|v| OscType::Float(*v)).collect());
        }
    }

    /// The session holds the initial values, every jaw change and the head poses.
    fn check(&self, dir: &std::path::Path, counted: u64) -> anyhow::Result<()> {
        use orbiters_contracts::performance::{self as perf, parameters};
        let bin = std::fs::read(dir.join(perf::PARAMETERS_FILE)).context("parameters.bin")?;
        let table: parameters::Table = serde_json::from_slice(&std::fs::read(dir.join(perf::PARAMETERS_TABLE)).context("parameters.json")?)?;
        let changes = parameters::read(&bin)?;
        let name = |c: &parameters::Change| table.parameters[c.id as usize].name.clone();
        let initial: Vec<String> =
            changes.iter().filter(|c| c.flags & parameters::flags::INITIAL != 0).map(|c| format!("{}={}", name(c), c.value.as_f32())).collect();
        let jaw = changes.iter().filter(|c| name(c) == "v2/JawOpen").count();
        let pose = changes.iter().filter(|c| name(c).starts_with("/tracking/vrsystem/head/pose[")).count();
        println!(
            "parameters: {} changes ({counted} in the manifest), initial {initial:?}, {jaw} jaw, {pose} head pose values, avatars {:?}",
            changes.len(),
            table.avatars
        );
        let sent = self.sent.get() as usize;
        anyhow::ensure!(counted as usize == changes.len(), "manifest counts {counted}, file has {}", changes.len());
        anyhow::ensure!(initial.contains(&"Viseme=7".to_string()) && initial.contains(&"Toggle=1".to_string()), "initial values {initial:?}");
        anyhow::ensure!(jaw == sent, "{jaw} jaw changes recorded, {sent} sent");
        anyhow::ensure!(pose == sent.div_ceil(4) * 6, "{pose} head pose values for {sent} frames");
        anyhow::ensure!(table.avatars.first().is_some_and(|a| a.id == "avtr_e2e" && a.time_ns == 0), "avatar {:?}", table.avatars);
        let times: Vec<u64> = changes.iter().filter(|c| c.flags == 0).map(|c| c.time_ns).collect();
        anyhow::ensure!(times.windows(2).all(|w| w[0] <= w[1]) && times.first().is_some_and(|t| *t > 500_000_000), "times {:?}", &times[..times.len().min(5)]);
        Ok(())
    }
}

/// N4N0 on an avatar with its prop and menu, a conversation under way, saved videos and the speech models installed.
/// Round 5's footprint: Orbiters' processes with the graphics card, the voice worker holding its speech models, the whole computer.
fn footprint_c5(base: &Snapshot) -> Snapshot {
    use orbiters_n4n0::status::ProcessUsage;
    let mut s = base.clone();
    let row = |name: &str, role: &str, part: bool, memory: f32, cpu: f32, gpu: f32, vram: f32| ProcessUsage { name: name.into(), cpu_percent: cpu, memory_mb: memory, part, role: role.into(), gpu_percent: Some(gpu), gpu_mb: Some(vram), gpu_shared_mb: Some(vram / 4.0),
        #[cfg(target_os = "macos")]
        threads: if part { 12 } else { 48 },
    };
    *s.n4n0.resources = vec![
        row("Orbiters - N4N0", "orbiters", false, 2140.0, 6.4, 4.0, 310.0),
        row(orbiters_i18n::tr("Window"), "window", true, 182.0, 2.1, 2.0, 120.0),
        row(orbiters_i18n::tr("Background service"), "", true, 64.0, 0.8, 0.0, 0.0),
        row(orbiters_i18n::tr("SteamVR overlay"), "overlay", true, 1210.0, 3.0, 2.0, 180.0),
        row(orbiters_i18n::tr("N4N0's ears"), "voice worker", true, 1650.0, 0.5, 0.0, 10.0),
        row("VRChat", "vrchat", false, 6840.0, 187.0, 55.0, 5100.0),
    ];
    s.n4n0.voice.running = true;
    s.settings.translate.enabled = true;
    s.footprint = crate::parts::footprint::Machine { cores: 16, cpu_percent: Some(23.0), memory_total_mb: Some(32_768.0), memory_used_mb: Some(18_432.0), gpu_percent: Some(61.0), vram_used_mb: Some(9000.0), watched: true, gpu_unavailable: false, ..Default::default() };
    #[cfg(target_os = "macos")]
    {
        s.footprint.gpu_percent = None;
        s.footprint.vram_used_mb = None;
        s.footprint.cpu_percent = None;
        s.n4n0.resources.retain(|p| p.role != "vrchat" && p.role != "overlay");
        s.n4n0.resources[0].memory_mb = 1896.0;
        s.n4n0.resources[0].cpu_percent = 3.4;
        s.n4n0.resources[0].threads = 36;
    }
    s
}

fn n4n0_snapshot(base: &Snapshot) -> Snapshot {
    use crate::state::{N4n0Confirmation, N4n0Face, N4n0Line, N4n0Who, ProcessUsage};
    let mut s = base.clone();
    s.vrchat.world.avatar_name = Some("Rexouium".into());
    s.vrchat.world.last_video = Some(orbiters_core::vrchat_log::VideoSeen { url: "https://www.youtube.com/watch?v=36YnV9STBqc".into(), at: None });
    s.settings.n4n0.afk_message_enabled = true;
    s.settings.n4n0.afk_message = "Getting food, back in 10!".into();
    s.settings.n4n0.pins = vec![orbiters_core::settings::Pin { parameter: "Hoodie".into(), value: orbiters_core::osc::OscValue::Bool(true) }];
    let line = |who, text: &str| N4n0Line { who, text: text.into(), at_ms: 0, streaming: false, refs: Vec::new() };
    let o = &mut s.n4n0;
    o.avatar_id = Some("avtr_7f3c2b1e-0d4a-4a7b-9c55-1f0e9a2b6c11".into());
    o.prop_sync = Some(8);
    o.bot = Some(true);
    o.bot_keeps_menu = true;
    o.manifest = true;
    o.controls = 42;
    o.face = N4n0Face::Talking;
    o.panel = Some("Done, hoodie on. Now go find\nyour friends instead of\ntalking to a floating ball.".into());
    *o.lines = vec![
        line(N4n0Who::You, "Nano, mets mon sweat à capuche"),
        line(N4n0Who::Note, "N4N0 set Clothes / Hoodie"),
        line(N4n0Who::N4n0, "Done, hoodie on. Now go find your friends instead of talking to a floating ball."),
        line(N4n0Who::You, "Plan a movie night for my community on Saturday at 9 pm"),
        line(N4n0Who::Note, "N4N0: create event draft…"),
        line(N4n0Who::N4n0, "Drafted “Movie night” for Saturday 21:00 in Cozy Cinema. Approve it on Orbiters and I'll announce it."),
    ];
    o.confirmations = vec![N4n0Confirmation {
        id: "c1".into(),
        title: "Publish “Movie night”".into(),
        summary: "Saturday 21:00 · Cozy Cinema · announced in #events".into(),
        approve_url: "https://orbiters.cc/confirm/c1".into(),
    }];
    o.quota = Some(orbiters_n4n0_core::assistant::Quota { used: 13, limit: 80, resets_at: None, own_key: false });
    o.voice = crate::state::VoiceStatus { installed: true, running: true, ..Default::default() };
    *o.videos = vec![
        orbiters_n4n0_core::videos::SavedVideo {
            url: "https://www.youtube.com/watch?v=36YnV9STBqc".into(),
            title: Some("Lo-fi beats to sit in a VRChat club to".into()),
            world: Some("The Black Cat".into()),
            saved_utc: "2026-10-20T22:14:03Z".into(),
        },
        orbiters_n4n0_core::videos::SavedVideo {
            url: "https://youtu.be/pUaeOcyzDrA".into(),
            title: None,
            world: Some("Palm Bay - Night".into()),
            saved_utc: "2026-10-18T21:33:48Z".into(),
        },
    ];
    *o.resources = vec![
        ProcessUsage { name: "Orbiters - N4N0".into(), cpu_percent: 1.6, memory_mb: 179.0, part: false, ..Default::default() },
        ProcessUsage { name: orbiters_i18n::tr("Window").into(), cpu_percent: 0.8, memory_mb: 96.0, part: true, ..Default::default() },
        ProcessUsage { name: orbiters_i18n::tr("Background service").into(), cpu_percent: 0.4, memory_mb: 31.0, part: true, ..Default::default() },
        ProcessUsage { name: orbiters_i18n::tr("SteamVR overlay").into(), cpu_percent: 0.4, memory_mb: 48.0, part: true, ..Default::default() },
        ProcessUsage { name: orbiters_i18n::tr("Capture worker").into(), cpu_percent: 0.0, memory_mb: 2.0, part: true, ..Default::default() },
        ProcessUsage { name: orbiters_i18n::tr("Helpers").into(), cpu_percent: 0.0, memory_mb: 2.0, part: true, ..Default::default() },
        ProcessUsage { name: "VRChat".into(), cpu_percent: 187.0, memory_mb: 6840.0, part: false, ..Default::default() },
    ];
    s
}

/// The sample avatar's saved states (`avatar`: the avatar worn): the second the default, the third with the pose and the
/// size.
fn sample_states(avatar: Option<String>) -> crate::state::StatesView {
    use crate::state::{StateView, StatesView};
    let state = |id: &str, name: &str, saved: &str, default: bool, pose: bool, size: bool, parameters: usize, pose_parameters: usize| StateView {
        id: id.into(),
        name: name.into(),
        saved_utc: saved.into(),
        default,
        pose,
        size,
        parameters,
        pose_parameters,
        eye_height: Some(1.62),
    };
    let states = vec![
        StateView { eye_height: None, ..state("s1", "Hoodie on", "2026-10-21T19:40:00Z", false, false, false, 46, 12) },
        state("s2", "Cosy evening", "2026-10-23T21:05:00Z", true, true, false, 46, 12),
        state("s3", "Tall and sitting", "2026-10-24T18:12:00Z", false, true, true, 46, 12),
    ];
    // The avatars' cards: the one worn, then others saved in before (one from before names were kept).
    let mut avatars = vec![
        crate::state::AvatarView {
            id: "avtr_2b8e41c7-5f1a-4d90-8e3b-77a1c0d4e9f2".into(),
            name: Some("Astrorex ✨ Noir".into()),
            worn: false,
            states: vec![
                state("u1", "Club night", "2026-10-22T23:10:00Z", true, false, false, 88, 0),
                state("u2", "Daytime", "2026-10-20T14:00:00Z", false, false, true, 88, 0),
            ],
        },
        crate::state::AvatarView {
            id: "avtr_9d04a3e2-1c55-4b7e-a0f1-2e6c8b5d7a13".into(),
            name: None,
            worn: false,
            states: vec![state("o1", "State 1", "2026-09-30T10:00:00Z", false, false, false, 12, 0)],
        },
    ];
    if let Some(id) = &avatar {
        avatars.insert(0, crate::state::AvatarView { id: id.clone(), name: Some("Rexouium".into()), worn: true, states: states.clone() });
    }
    let locomotion = avatar.as_ref().map(|_| crate::state::LocomotionView {
        system_id: "gogoloco_1_8_6".into(),
        system_name: "GoGo Loco 1.8.6".into(),
        unwritable: vec!["desktop_posture_upright".into()],
        has_float: true,
        secondary_systems: Vec::new(),
    });
    StatesView { avatar_id: avatar, avatar_name: Some("Rexouium".into()), states, note: None, saving: false, avatars, locomotion, pose_carry: None }
}

fn with_account(base: &Snapshot, state: crate::state::AccountState, error: Option<&str>) -> Snapshot {
    let mut s = base.clone();
    s.account.state = state;
    s.account.error = error.map(str::to_string);
    s
}

/// Home as a Mac's headset has it without a game, all of it made up (`--headset-overlay-run`, and the tests of its order).
#[cfg(target_os = "macos")]
pub(crate) fn headset_home() -> Snapshot {
    mac_b1268_vr_wifi::home(idle_snapshot(&Settings::default(), &[]))
}

pub(crate) fn idle_snapshot(settings: &Settings, sessions: &[orbiters_core::bundle::SessionSummary]) -> Snapshot {
    let mut s = Snapshot::new(settings.clone());
    s.account.state = crate::state::AccountState::SignedIn { username: "Orbit".into() };
    s.vrchat.running = true;
    s.vrchat.log_found = true;
    *s.vrchat.world = WorldState {
        world_id: Some("wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b".into()),
        world_name: Some("Canine Test Lab".into()),
        instance: Some("12345~private".into()),
        in_world: true,
        log_file: Some(PathBuf::from(r"C:\Users\Orbit\AppData\LocalLow\VRChat\VRChat\output_log_2026-10-20_01-12-44.txt")),
        ..Default::default()
    };
    *s.sources = vec![SpoutSourceInfo { name: "VRChat".into(), width: 1920, height: 1080, format: 87, description: String::new() }];
    s.osc.enabled = true;
    s.osc.listening = true;
    s.osc.advertising = true;
    s.osc.port = Some(9001);
    s.osc.vrchat_found = true;
    s.osc.values = 214;
    s.steamvr.running = true;
    s.steamvr.overlay = true;
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    s.steamvr.calibration = Some(crate::state::CalibrationInfo { head_height_m: 1.63, arm_span_m: 1.41, devices: 6, utc_ms: now_ms - 7 * 60_000 });
    s.settings.performance.record_mic = true;
    *s.mics = vec![
        orbiters_core::protocol::AudioDeviceInfo { id: "index".into(), name: "Microphone (Valve Index)".into(), default: true },
        orbiters_core::protocol::AudioDeviceInfo { id: "desk".into(), name: "Desk microphone (USB)".into(), default: false },
    ];
    s.storage.used_bytes = sessions.iter().map(|x| x.size_bytes).sum();
    s.storage.sessions = sessions.len();
    let trimmable: Vec<u64> = sessions.iter().filter(|x| x.reconstruction.is_some() && x.capture_bytes > 0).map(|x| x.capture_bytes).collect();
    s.storage.capture_bytes = trimmable.iter().sum();
    s.storage.capture_sessions = trimmable.len();
    s.storage.free_bytes = Some(512_000_000_000);
    s.worker.ready = true;
    s
}

/// A made-up camera path when no session is at hand.
/// A coverage map for the recording shot: seen from many directions along the path, fewer farther out, from one or
/// two at the edge, and a wall around it all; with two hints.
fn sample_coverage(trail: &[[f32; 3]]) -> CoverageMap {
    let cell = 0.5f32;
    let (lo, hi) = trail.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[2])], [hi[0].max(p[0]), hi[1].max(p[2])]));
    let (x0, z0) = (((lo[0] - 7.0) / cell).floor() * cell, ((lo[1] - 7.0) / cell).floor() * cell);
    let (width, depth) = ((((hi[0] - lo[0]) + 14.0) / cell) as u32, (((hi[1] - lo[1]) + 14.0) / cell) as u32);
    let mut cells = vec![0u8; (2 * width * depth) as usize];
    for iz in 0..depth {
        for ix in 0..width {
            let (x, z) = (x0 + (ix as f32 + 0.5) * cell, z0 + (iz as f32 + 0.5) * cell);
            let near = trail.iter().step_by(4).map(|p| ((p[0] - x).powi(2) + (p[2] - z).powi(2)).sqrt()).fold(f32::MAX, f32::min);
            let i = (2 * (iz * width + ix)) as usize;
            let (directions, bits) = match near {
                d if d < 2.0 => (9, coverage::FLOOR | coverage::HIGH | coverage::LOW),
                d if d < 3.5 => (4, coverage::FLOOR | coverage::LOW),
                d if d < 5.0 => (2, coverage::FLOOR | coverage::GRAZING),
                d if d < 5.5 => (2, coverage::OBSTACLE | coverage::GRAZING),
                _ => (0, 0),
            };
            cells[i] = directions;
            cells[i + 1] = bits;
        }
    }
    CoverageMap {
        cell_m: cell,
        x0,
        z0,
        width,
        depth,
        cells,
        floor_y: Some(0.0),
        hints: vec![
            "What is behind you to the left (about 5 m away) was only seen from one direction: look at it from another angle too.".into(),
            "Crouch or raise the camera for a moment: everything so far was seen from one height.".into(),
        ],
    }
}

fn spiral() -> Vec<[f32; 3]> {
    (0..400)
        .map(|i| {
            let t = i as f32 * 0.05;
            [t.cos() * (3.0 + t * 0.4), 1.6, t.sin() * (3.0 + t * 0.4)]
        })
        .collect()
}

/// A backend that does nothing: the overlay shots press buttons (Calibrate) without touching the app's files.
pub(crate) struct Still;

/// What the settings' presses asked [`Still`] to save, in order, in tests: a live test reads it back as the service would apply it.
#[cfg(test)]
pub(crate) static STILL_PATCHES: std::sync::Mutex<Vec<serde_json::Value>> = std::sync::Mutex::new(Vec::new());

impl crate::backend::Backend for Still {
    fn n4n0(&self, _command: crate::ipc::N4n0Command) {}

    fn view(&self) -> std::sync::Arc<Snapshot> {
        std::sync::Arc::new(Snapshot::new(Settings::default()))
    }
    fn take_notices(&self) -> Vec<controller::Notice> {
        Vec::new()
    }
    fn library_version(&self) -> u64 {
        0
    }
    fn attach(&self, _ctx: &egui::Context) {}
    fn start_capture(&self) {}
    fn stop_capture(&self) {}
    fn pause_capture(&self, _paused: bool) {}
    fn start_test_capture(&self) {}
    fn import_raw_capture(&self, _dir: PathBuf) {}
    fn patch_settings(&self, _patch: serde_json::Value) {
        #[cfg(test)]
        STILL_PATCHES.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(_patch);
    }
    fn trash_session(&self, _dir: PathBuf) {}
    fn clean_up(&self, _trim: Vec<PathBuf>, _delete: Vec<PathBuf>) {}
    fn reconstruct(&self, _dir: PathBuf) {}
    fn stop_reconstruction(&self) {}
    fn unqueue_reconstruction(&self, _dir: PathBuf) {}
    fn send_to_mixer(&self, _dir: PathBuf, _title: String) {}
    fn sign_in(&self) {}
    fn reopen_sign_in(&self) {}
    fn cancel_sign_in(&self) {}
    fn sign_out(&self) {}
    fn request_worker_log(&self) {}
    fn worker_log(&self) -> Option<Vec<String>> {
        None
    }
    fn upload_pictures(&self, _world_id: String, _world_name: String, _paths: Vec<PathBuf>) {}
    fn upload_preview(&self, _world_id: String, _world_name: String, _session: PathBuf) {}
    fn request_maps(&self) {}
    fn maps(&self) -> Option<crate::state::MapsMine> {
        None
    }
    fn frames(&self, _chunk: crate::state::FrameChunk) {}
    fn headset(&self, _in_use: bool) {}
    fn walk_boost(&self, _strength: f32) {}
    fn osc_reconnect(&self) {}
    fn updates(&self, _action: crate::ipc::UpdateAction) {}
    fn quit(&self) {}
}

/// `--only overlay`: N4N0's menu pages as the overlay paints them. (The dashboard tab, the window's Home since batch
/// 1130 P, is `--only dashboard`.)
fn overlay_shots(out: &std::path::Path, settings: &Settings) -> anyhow::Result<()> {
    let sessions = controller::list_sessions(&settings.sessions_dir);
    let mut idle = idle_snapshot(settings, &sessions);
    idle.steamvr.running = true;
    idle.steamvr.overlay = true;
    idle.osc.vrchat_found = true;
    idle.osc.values = 214;
    let mut talking = n4n0_snapshot(&with_account(&idle, crate::state::AccountState::SignedIn { username: "Desktop Tester".into() }, None));
    talking.vrchat.running = true;
    overlay_menu_shots(out, &talking)
}

/// N4N0's menu pages sharing 3D captures (screen version 12's pages), driven as the overlay drives it: the
/// service's snapshot followed (the sample captures, then the sample friends), presses as a player makes them, drawn in
/// the overlay's look. The pictures are the sample thumbnails, never this computer's sessions.
fn overlay_menu_shots(out: &std::path::Path, snap: &Snapshot) -> anyhow::Result<()> {
    use crate::menu_host::MenuHost;
    use crate::overlay::menu_pages::{sample_captures, sample_friends, sample_rgba};
    use orbiters_n4n0_core::captures::Friends;
    use orbiters_n4n0_core::menu::Target;
    let backend: Ctl = std::sync::Arc::new(Still);
    let mut snap = snap.clone();
    *snap.n4n0.captures = sample_captures();
    let mut canvas = crate::overlay::Canvas::new(1024, 576);
    // The overlay's own menu (batch 1218 O9): Share with friends looks for a friend on its own page.
    let mut host = MenuHost::new(canvas.ctx().clone()).holding(orbiters_n4n0::MenuHolder::Overlay);
    for row in &snap.n4n0.captures.history {
        let (w, h, rgba) = sample_rgba(row.key.trim_start_matches("sample").parse().unwrap_or(0));
        host.put_picture(&row.picture_key(), egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba));
    }
    host.open(&snap);
    host.follow(&snap);
    let press = |host: &mut MenuHost, snap: &Snapshot, target: Target| {
        let effects = host.press(target);
        host.effects(effects, snap, &backend);
    };
    let mut shoot = |host: &MenuHost, name: &str, hover: Target| -> anyhow::Result<()> {
        use crate::overlay::menu_ui::{self, Skin, View};
        use orbiters_n4n0_core::menu::layout;
        let hover = layout::shown(&host.menu).elements.iter().position(|e| e.target == hover);
        let picture = |id: &str| host.picture(id, false);
        // In the run's language (`--language`): English unless asked.
        let view = View { menu: &host.menu, hover, pressed: None, picture: &picture, time: 0.4, skin: Skin::current() };
        let rgba = canvas.paint(0.4, |p| menu_ui::draw(p, pos2(0.0, 0.0), &view)).to_vec();
        let path = out.join(format!("{name}.png"));
        save_png(&path, &over_ground(&rgba, 1024, 576))?;
        println!("{}", path.display());
        Ok(())
    };
    press(&mut host, &snap, Target::Photo);
    shoot(&host, "overlay-menu-photo-share", Target::ShareLatestTo)?;
    // The two pictures as buttons: one hovered; greyed out while a timer counts; what stopped or warns about a picture.
    use orbiters_n4n0_core::menu::PhotoMode;
    shoot(&host, "overlay-menu-photo-two-hover", Target::TakeOf(PhotoMode::World))?;
    host.menu.countdown = Some(3);
    shoot(&host, "overlay-menu-photo-two-countdown", Target::Back)?;
    host.menu.countdown = None;
    host.menu.notice = Some("Your avatar is in this picture: see Capture".into());
    shoot(&host, "overlay-menu-photo-two-notice", Target::Back)?;
    host.menu.notice = None;
    press(&mut host, &snap, Target::History);
    shoot(&host, "overlay-menu-history", Target::SharePublic(3))?;
    // Share to …: the friends come with the next snapshot, two are chosen.
    press(&mut host, &snap, Target::ShareTo(0));
    shoot(&host, "overlay-menu-share-to-loading", Target::FindFriend)?;
    *snap.n4n0.friends = Friends::ready(sample_friends());
    host.follow(&snap);
    press(&mut host, &snap, Target::Friend(0));
    press(&mut host, &snap, Target::Friend(4));
    shoot(&host, "overlay-menu-share-to", Target::SendShare)?;
    // Batch 1218 O9: the search is on Share with friends itself. Its field takes the keys, the friends found stay above
    // them as each letter is typed, and choosing, paging and Send stay at hand while typing.
    press(&mut host, &snap, Target::FindFriend);
    shoot(&host, "overlay-menu-share-find-empty", Target::FindFriend)?;
    press(&mut host, &snap, Target::Key('a'));
    shoot(&host, "overlay-menu-share-find-typing", Target::Friend(1))?;
    press(&mut host, &snap, Target::Friend(1));
    shoot(&host, "overlay-menu-share-find-chosen", Target::SendShare)?;
    press(&mut host, &snap, Target::Symbols);
    shoot(&host, "overlay-menu-share-find-symbols", Target::Key('1'))?;
    press(&mut host, &snap, Target::Letters);
    for c in "qq".chars() {
        press(&mut host, &snap, Target::Key(c));
    }
    shoot(&host, "overlay-menu-share-find-none", Target::Backspace)?;
    press(&mut host, &snap, Target::Backspace);
    press(&mut host, &snap, Target::Backspace);
    // A notice while typing: said between the friends and the keys.
    host.menu.notice = Some(orbiters_i18n::tr!("At most {count} friends at a time", count = orbiters_n4n0_core::captures::RECIPIENTS_MAX));
    shoot(&host, "overlay-menu-share-find-notice", Target::Friend(1))?;
    host.menu.notice = None;
    press(&mut host, &snap, Target::Done);
    shoot(&host, "overlay-menu-share-find-done", Target::FindFriend)?;
    press(&mut host, &snap, Target::FindFriend);
    press(&mut host, &snap, Target::Backspace);
    press(&mut host, &snap, Target::Done);
    press(&mut host, &snap, Target::SendShare);
    *snap.n4n0.friends = Friends::None;
    // The flagged capture's Share publicly: the warning first.
    press(&mut host, &snap, Target::SharePublic(2));
    shoot(&host, "overlay-menu-explicit", Target::ShareAnyway)?;
    Ok(())
}

/// A premultiplied RGBA picture over a dark grey ground.
fn over_ground(rgba: &[u8], width: u32, height: u32) -> egui::ColorImage {
    let ground = [38u8, 40, 46];
    let pixels: Vec<u8> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| {
            let a = p[3] as u32;
            let mix = |c: u8, g: u8| (c as u32 + g as u32 * (255 - a) / 255).min(255) as u8;
            [mix(p[0], ground[0]), mix(p[1], ground[1]), mix(p[2], ground[2]), 255]
        })
        .collect();
    egui::ColorImage::from_rgba_premultiplied([width as usize, height as usize], &pixels)
}

/// A member with calls on, three friends who can be called and one calling.
/// `snap` with a call connected and "Talk with N4N0?" up (half its time left).
/// The member's Explorer points as the server would say them (REQUEST13), with its titles.
fn with_explorer_points(snap: &Snapshot, points: f64) -> Snapshot {
    use orbiters_core::explorer::{Explorer, Next, Title};
    let titles: Vec<Title> = [("explorer", 10.0, "Explorer"), ("navigator", 50.0, "Navigator"), ("discoverer", 100.0, "Discoverer"), ("marcoPolo", 500.0, "Marco polo"), ("multiverseTraveler", 1000.0, "Multiverse traveler")]
        .map(|(key, points, name)| Title { key: key.into(), points, name: name.into() })
        .to_vec();
    let title = titles.iter().rev().find(|t| t.points <= points).cloned();
    let next = titles.iter().find(|t| t.points > points).map(|t| Next { key: t.key.clone(), points: t.points, name: t.name.clone(), remaining: t.points - points });
    let mut s = snap.clone();
    s.explorer.points = Some(Explorer { points, half_points: Some((points * 2.0) as i64), title, next, titles, rank: None });
    s
}

/// "No 3D picture of this world yet" up, a picture there earning 1 point (long enough for the frames the harness paints).
fn with_world_notice(snap: &Snapshot) -> Snapshot {
    let mut s = snap.clone();
    let now = crate::controller::explorer::now_ms();
    s.explorer.notice = Some(crate::controller::explorer::WorldNotice { id: 1, world_id: "wrld_sample".into(), world_name: "Sample world".into(), earns: Some(1.0), until_ms: now + 600_000, for_ms: 1_000_000, switch: None, off: false });
    s
}

/// [`with_world_notice`] on an avatar without the capture kit: its switch to `name` (none: the demo avatar), in `state`.
fn with_world_notice_switch(snap: &Snapshot, name: Option<&str>, state: crate::controller::notice_switch::SwitchState) -> Snapshot {
    let mut s = with_world_notice(snap);
    s.worn_kit = Some(false);
    if let Some(n) = s.explorer.notice.as_mut() {
        let avatar_id = if name.is_some() { "avtr_00000000-0000-4000-8000-000000000001" } else { crate::controller::notice_switch::DEMO_AVATAR_ID };
        n.switch = Some(crate::controller::notice_switch::Switch { avatar_id: avatar_id.into(), name: name.map(str::to_owned), state });
    }
    s
}

fn with_wake_offer(snap: &Snapshot) -> Snapshot {
    use crate::state::{CallPhase, CallView};
    let mut s = snap.clone();
    s.n4n0.calls.call = Some(CallView { number: 1, name: "Nova Fox".into(), phase: CallPhase::Connected, connecting_again: false, incoming: false, connected_at_ms: Some(crate::wake_offer::now_ms() - 192_000), muted: false, mic_level: 0.2, remote_level: 0.4 });
    // Long enough for the frames the harness paints.
    s.n4n0.voice.wake_offer = Some(orbiters_n4n0::status::WakeOffer { id: 1, until_ms: crate::wake_offer::now_ms() + 600_000, for_ms: 1_200_000 });
    s
}

/// `snap` with a friend's offer to look at a 3D picture together up (most of its time left).
fn with_share_offer(snap: &Snapshot) -> Snapshot {
    let mut s = snap.clone();
    let now = crate::wake_offer::now_ms();
    s.shared_view.set(crate::state::SharedViewStatus {
        offer: Some(crate::state::ShareOffer { id: 1, from: "Nova Fox".into(), title: "The Black Cat".into(), until_ms: now + 600_000, for_ms: 800_000 }),
        ..Default::default()
    });
    s
}

/// The account without N4N0 calls (`n4n0-calls`): what the service publishes then.
fn without_calls(snap: &Snapshot) -> Snapshot {
    let mut s = snap.clone();
    s.n4n0.calls.set(orbiters_n4n0::status::CallsStatus::default());
    s
}

/// Batch 1130 K: three friend alerts (made-up friends) for the VRChat account on show, and one of another account's.
fn with_friend_alerts(snap: &Snapshot) -> Snapshot {
    use orbiters_core::launcher::{Friend, Presence, Source, Status, Whereabouts};
    use orbiters_n4n0_core::watches::{Watch, When};
    let mut s = snap.clone();
    let me = "usr_0a1b2c3d-0000-4000-8000-0000000000ff";
    s.launcher.source = Source::SignedIn { user_id: me.into(), name: "orbit_sample".into() };
    let friend = |id: &str, name: &str, status, presence, whereabouts| Friend { id: id.into(), name: name.into(), status, presence, whereabouts, ..Default::default() };
    s.launcher.friends = vec![
        friend("usr_0a1b2c3d-0000-4000-8000-0000000000a1", "Pebble", Status::AskMe, Presence::InGame, Whereabouts::Private),
        friend("usr_0a1b2c3d-0000-4000-8000-0000000000a2", "Moss", Status::Offline, Presence::Offline, Whereabouts::Offline),
        friend("usr_0a1b2c3d-0000-4000-8000-0000000000a3", "Juniper Vale", Status::Active, Presence::Website, Whereabouts::Website),
    ]
    .into();
    let watch = |id: u64, account: &str, friend: &str, name: &str, when, every| Watch { by: Default::default(), id, account: account.into(), friend: friend.into(), name: name.into(), when, every, made_at: 0, armed: true, fired: 0, contains: None, on: true };
    s.friend_watch.watches = vec![
        watch(1, me, "usr_0a1b2c3d-0000-4000-8000-0000000000a1", "Pebble", When::JoinMe, false),
        watch(2, me, "usr_0a1b2c3d-0000-4000-8000-0000000000a2", "Moss", When::Online, true),
        watch(3, me, "usr_0a1b2c3d-0000-4000-8000-0000000000a3", "Juniper Vale", When::WithMe, false),
        watch(4, "usr_0a1b2c3d-0000-4000-8000-0000000000ee", "usr_0a1b2c3d-0000-4000-8000-0000000000a4", "Kestrel", When::Busy, false),
    ];
    s
}

fn with_calls(snap: &Snapshot, ringing: bool) -> Snapshot {
    use crate::state::{CallContact, CallLink, CallPhase, CallView};
    let mut s = snap.clone();
    s.settings.n4n0.calls = true;
    s.n4n0.calls.link = CallLink::Linked { account: "usr_a1c3e5f7-2b4d-4f6a-8c0e-1a2b3c4d5e6f".into() };
    s.n4n0.calls.contacts =
        ["Kiri", "Nova Fox", "Rexouium Fan"].iter().enumerate().map(|(i, n)| CallContact { id: format!("c_{i}"), name: n.to_string() }).collect();
    if ringing {
        s.n4n0.calls.call = Some(CallView {
            number: 1,
            name: "Nova Fox".into(),
            phase: CallPhase::Ringing,
            incoming: true,
            connecting_again: false,
            connected_at_ms: None,
            muted: false,
            mic_level: 0.0,
            remote_level: 0.0,
        });
    }
    s
}

#[cfg(test)]
mod dashboard_tests {
    use super::*;

    /// Verify2-r21 M5: every frame of every scene, laid out: what shows over the page and takes a press or a key said so as
    /// it was shown. In a process of its own (this same executable, [`the_layers_walk`]): the screenshots' private folders
    /// stand for a whole process.
    #[test]
    fn every_layer_over_the_page_says_it_is_shown() {
        // Each eighth of the scenes in a process.
        const PARTS: usize = 8;
        let walks: Vec<_> = (0..PARTS).map(|part| {
            let out = std::env::temp_dir().join(format!("orbiters-layers-{}-{part}", std::process::id()));
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args(["--exact", "screenshot::dashboard_tests::the_layers_walk", "--ignored", "--nocapture"]).env("ORBITERS_LAYERS_OUT", &out).env("ORBITERS_LAYERS_PART", format!("{part}/{PARTS}")).env("RUST_MIN_STACK", (32 << 20).to_string());
            // Nothing of the network's: whatever a page asks for goes to a proxy that is not there.
            for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"] {
                child.env(name, "http://127.0.0.1:9");
            }
            for name in ["NO_PROXY", "no_proxy", "ORBITERS_HARNESS_FIXTURES", "ORBITERS_SCREENSHOT_SCROLL", "ORBITERS_SCREENSHOT_PICTURE_FOLDERS", "ORBITERS_SCREENSHOT_KEEP_SANDBOX"] {
                child.env_remove(name);
            }
            std::thread::spawn(move || {
                let done = child.output().unwrap();
                let _ = std::fs::remove_dir_all(&out);
                done
            })
        }).collect();
        let done: Vec<_> = walks.into_iter().map(|w| w.join().unwrap()).collect();
        let end = |t: &str| t.lines().rev().take(40).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
        let wrong: Vec<String> = done.iter().filter(|d| !d.status.success()).map(|d| format!("{}\n{}", end(&String::from_utf8_lossy(&d.stdout)), end(&String::from_utf8_lossy(&d.stderr)))).collect();
        assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
        let said: String = done.iter().map(|d| String::from_utf8_lossy(&d.stdout).to_string()).collect();
        let scenes = said.lines().filter(|l| l.ends_with(".png")).count();
        assert!(scenes > 200, "{scenes} scenes walked: {}", end(&said));
        // What holds the foreground in its scene, verify2's table of owners among them; and what does not.
        let held = [
            "launcher-small-drawer", "launcher-modal", "launcher-mine-icons", "videos-picker", "gallery-folders", "gallery-folders-click", "projects-preview-open",
            "projects-preview-sheet", "projects-menu", "projects-new-covers", "gallery-open", "gallery-requests", "gallery-instance", "consent-start",
        ];
        let free = ["launcher-list", "projects-detail", "videos", "gallery-mixed", "gallery-select", "events", "settings"];
        let wrong: Vec<String> = held.iter().map(|n| (n, true)).chain(free.iter().map(|n| (n, false))).filter_map(|(name, holds)| {
            let line = format!("scene {name}: the foreground is held: ");
            match said.lines().find_map(|l| l.strip_prefix(line.as_str())) {
                Some(is) if is == holds.to_string() => None,
                is => Some(format!("{name}: {is:?}, not {holds}")),
            }
        }).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
        // Round 4 of batch 1201 D: in every scene with a modal, popup, list or sheet up, the wheel never reaches the page
        // under it (the Previous instances list and the friend's profile did); at least the scenes of the table above.
        let leaks: Vec<&str> = said.lines().filter(|l| l.contains(" to the page")).collect();
        assert!(leaks.is_empty(), "{leaks:#?}");
        let covered = said.lines().filter(|l| l.contains(": the wheel stays over ")).count();
        assert!(covered >= held.len(), "{covered} scenes with a layer holding the foreground probed");
    }

    /// The walk of [`every_layer_over_the_page_says_it_is_shown`], alone in its process.
    #[test]
    #[ignore]
    fn the_layers_walk() {
        let out = std::env::var("ORBITERS_LAYERS_OUT").expect("ORBITERS_LAYERS_OUT");
        let part = std::env::var("ORBITERS_LAYERS_PART").expect("ORBITERS_LAYERS_PART");
        let args: Vec<String> = ["--screenshot", out.as_str(), "--layers", part.as_str()].iter().map(|a| a.to_string()).collect();
        let _roots = crate::harness::prepare(&args).unwrap();
        run(&args[1..]).unwrap();
    }

    /// What a scene stands in for is in its own process's folders (`orbiters_core::paths::stand_ins`): several make the same
    /// scenes at once, and a fixed name in the system's temporary folder is one file for all of them.
    #[test]
    fn no_scene_has_a_fixed_name_in_the_temporary_folder() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut wrong = Vec::new();
        for (file, text) in orbiters_core::source::named(&src) {
            // (The load of Settings' own try of the FPS booster: one program of that name at a time, on purpose.)
            if file == "controller/booster.rs" {
                continue;
            }
            let flat: String = text.split_whitespace().collect();
            wrong.extend(flat.match_indices("temp_dir().join(\"").map(|(at, _)| format!("{file}: {}", flat[at..].chars().take(60).collect::<String>())));
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// Verify2-r21 M5: an `Area` is made through `orbiters_ui::front` and nowhere else, and what draws on a layer of its own
    /// says so there.
    #[test]
    fn areas_are_made_through_front_only() {
        fn sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    sources(&p, out);
                } else if p.extension().is_some_and(|e| e == "rs") {
                    out.push(p);
                }
            }
        }
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        sources(&here.join("src"), &mut files);
        sources(&here.join("../orbiters-ui/src"), &mut files);
        let mut wrong = Vec::new();
        for f in files.iter().filter(|f| !f.ends_with("front.rs") && !f.ends_with("screenshot.rs")) {
            let text = std::fs::read_to_string(f).unwrap();
            let lines: Vec<&str> = text.lines().collect();
            for (n, line) in lines.iter().enumerate() {
                let area = line.replace("ScrollArea::new(", "").contains("Area::new(");
                let window = line.contains("egui::Window::new(") || line.contains("egui::Modal::new(");
                // A layer drawn without an area: said in the line before.
                let layer = line.contains(".layer_id(layer") && !(n > 0 && lines[n - 1].contains("front::layer("));
                // And one that is only painted on.
                let painted = line.contains("layer_painter(") && line.contains("LayerId::new(");
                if area || window || layer || painted {
                    wrong.push(format!("{}:{}: {}", f.display(), n + 1, line.trim()));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
