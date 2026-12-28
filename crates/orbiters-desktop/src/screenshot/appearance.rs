//! `--only appearance`: Settings' Appearance (the default look, palettes, fonts, each background's still frame, the fonts of this
//! computer as a made-up list, a small window), and pages of the app under another look. `--appearance
//! <palette>[:<font>[:<background>[:<its colours>]]]` draws any scene in a look (`aurora:nunito:aero-shards`,
//! `orbiters:nunito:pattern-waves:accent`).

use super::{Page, Scenario};
use crate::app::App;
use crate::appearance::PALETTES;
use orbiters_core::appearance::{AppearanceSettings, Background, CustomBlur, CustomLook, LensShape};

/// A made-up picture of one's own (a dusk sky over hills, painted here), kept as the app keeps a chosen one: its name.
pub(super) fn sample_picture() -> Option<String> {
    let dir = orbiters_core::paths::stand_ins().join("appearance");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("dusk.png");
    let (w, h) = (1920u32, 1080u32);
    let image = image::RgbImage::from_fn(w, h, |x, y| {
        let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
        let hill = 0.72 + 0.06 * (u * 7.0).sin() + 0.03 * (u * 17.0 + 1.0).sin();
        let sun = ((u - 0.68).powi(2) + ((v - 0.52) * 0.56).powi(2)).sqrt();
        let sky = [40.0 + 200.0 * v, 30.0 + 90.0 * v, 90.0 - 30.0 * v];
        let glow = (1.0 - (sun / 0.09).min(1.0)) * 255.0;
        let px = if v > hill { [18.0 + 10.0 * u, 14.0, 30.0] } else { [sky[0] + glow * 0.3, sky[1] + glow * 0.25, sky[2] + glow * 0.1] };
        image::Rgb(px.map(|c| c.clamp(0.0, 255.0) as u8))
    });
    image.save(&path).ok()?;
    crate::wallpaper_picture::keep(&path).ok()
}

/// A made-up video of one's own (the tests' two seconds of dusk), kept as the app keeps a chosen one: its name.
pub(super) fn sample_video() -> Option<String> {
    let dusk = crate::screenshot::crate_folder().join("src/controller/testdata/dusk-320x180-2s.mp4");
    crate::wallpaper_picture::keep_any(&dusk).ok()
}

/// Batch 1232: one's own picture under a filter and a blur, at their default and their extremes (`custom-<variant>`).
fn custom_of(variant: &str) -> Option<CustomLook> {
    let d = CustomLook::default();
    Some(match variant {
        "default" | "video" => d,
        "filter-none" => CustomLook { filter_opacity: 0.0, ..d },
        "filter-white" => CustomLook { filter_color: Some([0xff, 0xff, 0xff]), filter_opacity: orbiters_core::appearance::FILTER_MOST, ..d },
        "filter-warm" => CustomLook { filter_color: Some([0xf4, 0xe6, 0xd0]), filter_opacity: 0.5, ..d },
        "filter-plum" => CustomLook { filter_color: Some([0x24, 0x10, 0x2e]), filter_opacity: 0.6, ..d },
        "blur-gaussian" => CustomLook { blur: CustomBlur::Gaussian, blur_amount: 1.0, ..d },
        "blur-lens" => CustomLook { blur: CustomBlur::Lens, blur_amount: 0.6, ..d },
        "blur-lens-star" => CustomLook { blur: CustomBlur::Lens, blur_amount: 1.0, lens_shape: LensShape::Star, ..d },
        "blur-lens-hexagon" => CustomLook { blur: CustomBlur::Lens, blur_amount: 1.0, lens_shape: LensShape::Hexagon, ..d },
        "rain" => CustomLook { rain: true, ..d },
        "blur-directional" => CustomLook { blur: CustomBlur::Directional, blur_amount: 1.0, ..d },
        _ => return None,
    })
}

/// A scene's look, after its name: `appearance-<page>-<palette>`, `-font-<font>`, `-bg-<background>`.
fn look_of(name: &str) -> Option<AppearanceSettings> {
    let rest = name.strip_prefix("appearance-")?;
    let mut a = AppearanceSettings::default();
    for p in &PALETTES {
        if rest.ends_with(&format!("-{}", p.name.to_lowercase())) {
            p.apply(&mut a);
        }
    }
    if let Some(font) = rest.strip_prefix("font-") {
        a.font = font.to_string();
    }
    if let Some((_, variant)) = rest.split_once("custom-") {
        a.background = Background::Picture;
        a.custom = custom_of(variant)?;
        a.picture = if variant == "video" { sample_video()? } else { sample_picture()? };
        return Some(a);
    }
    // `-pixels-bg-<background>`, `-ascii-bg-<background>`: under a style (batch 1260).
    if rest.contains("pixels-bg-") {
        a.background_style = Some(orbiters_core::appearance::BackgroundStyle::PixelArt);
    } else if rest.contains("ascii-bg-") {
        a.background_style = Some(orbiters_core::appearance::BackgroundStyle::Ascii);
    }
    if let Some((_, id)) = rest.split_once("bg-") {
        a.background = crate::appearance::background_named(id)?;
        if a.background == Background::Picture {
            a.picture = sample_picture()?;
        }
    }
    // The look before 2026-12-08: Orbiters' own face, no background (still one press away in Appearance).
    if rest == "page-plain" {
        (a.font, a.background, a.background_colors) = (String::new(), Background::None, orbiters_core::appearance::BackgroundColors::Own);
    }
    if rest == "dark-accent" {
        a.accent = [0x23, 0x2a, 0x78];
    }
    Some(a)
}

/// What a scene does on its first frame; true when it shows a setting of its own.
pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    let Some(rest) = name.strip_prefix("appearance-") else { return false };
    let at = match rest {
        r if r.starts_with("bg-") => "appearance.background",
        r if r.starts_with("custom-blur") => "appearance.blur",
        r if r.starts_with("custom-") => "appearance.filter",
        r if r.starts_with("font-") || r == "fonts" => "appearance.font",
        "dark-accent" => "appearance.own-accent",
        r if r.starts_with("glass") => "appearance.glass",
        r if r.starts_with("page") => "appearance",
        _ => return false,
    };
    app.open_settings(at, now);
    app.settings_mut().quietly();
    if rest == "fonts" {
        app.settings_mut().stage_fonts(&["Arial", "Bahnschrift", "Candara", "Comic Sans MS", "Georgia", "Trebuchet MS", "Verdana"]);
    }
    true
}

/// Batch 1260: what glass is like, as it is and tuned to where every slider goes.
pub(super) fn append_glass(scenarios: &mut Vec<Scenario>) {
    use orbiters_core::appearance::{Fill, GlassLook};
    let snapshot = scenarios[0].snapshot.clone();
    for (name, glass) in [
        ("appearance-glass", GlassLook::USUAL),
        ("appearance-glass-most", GlassLook { blur: GlassLook::MOST_BLUR, refraction: GlassLook::MOST, edge_light: GlassLook::MOST, tint: GlassLook::MOST, saturation: GlassLook::MOST }),
        ("appearance-glass-least", GlassLook { blur: GlassLook::LEAST_BLUR, refraction: 0, edge_light: 0, tint: 0, saturation: 0 }),
    ] {
        let mut s = snapshot.clone();
        let a = &mut s.settings.appearance;
        (a.elements, a.frames, a.glass) = (Some(Fill::Glass), Some(Fill::Glass), glass);
        scenarios.push(Scenario { name, page: Page::Settings, snapshot: s, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let snapshot = scenarios[0].snapshot.clone();
    let mut add = |name: &'static str, page: Page| {
        let mut s = snapshot.clone();
        if let Some(a) = look_of(name) {
            // (The run's own theme, corners and surfaces stay: `--looks`, `--appearance retro`.)
            let run = &s.settings.appearance;
            s.settings.appearance = AppearanceSettings { theme: run.theme, retro_color: run.retro_color, retro_pictures: run.retro_pictures, corners: run.corners, elements: run.elements, frames: run.frames, ..a };
        }
        scenarios.push(Scenario { name, page, snapshot: s, frames: 90, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    };
    for name in [
        "appearance-page-orbiters",
        "appearance-page-aurora",
        "appearance-page-ember",
        "appearance-page-midnight",
        "appearance-page-moonlight",
        "appearance-dark-accent",
        "appearance-font-nunito",
        "appearance-font-roboto-slab",
        "appearance-fonts",
        "appearance-bg-aero-shards",
        // Round 3: both Aero Shards.
        "appearance-bg-aero-shards-2",
        "appearance-bg-grainient",
        "appearance-bg-gradient-waves",
        "appearance-bg-pattern-waves",
        "appearance-bg-gradient-ascii",
        "appearance-bg-leaf-shadow",
        // Batch 1129 E3: Neon Glyphs, a picture of one's own.
        "appearance-bg-neon-glyphs",
        "appearance-bg-picture",
        // 2026-12-08: Nunito over Pattern waves is the default look; the look before it, chosen.
        "appearance-page-plain",
        // Batch 1232: Wool Stitches; one's own picture under its filter and blur, at the default and the extremes; a video.
        "appearance-bg-wool-stitches",
        // Batch 1260: scenes that answer the pointer, and the styles over a scene and over one's own picture.
        "appearance-bg-koi-pond",
        // The settings of the desktop behind the window, before it opens again as such.
        "appearance-bg-see-through",
        "appearance-custom-rain",
        "appearance-custom-default",
        "appearance-custom-filter-none",
        "appearance-custom-filter-white",
        "appearance-custom-filter-plum",
        "appearance-custom-blur-gaussian",
        "appearance-custom-blur-lens-star",
        "appearance-custom-blur-lens-hexagon",
        "appearance-custom-blur-directional",
        "appearance-custom-video",
    ] {
        add(name, Page::Settings);
    }
    for name in [
        "appearance-home-aurora",
        "appearance-home-ember",
        "appearance-home-bg-aero-shards",
        "appearance-home-bg-aero-shards-2",
        "appearance-home-bg-grainient",
        "appearance-home-bg-gradient-waves",
        "appearance-home-bg-pattern-waves",
        "appearance-home-bg-gradient-ascii",
        "appearance-home-bg-leaf-shadow",
        "appearance-home-bg-neon-glyphs",
        "appearance-home-bg-picture",
        "appearance-home-bg-wool-stitches",
        "appearance-home-bg-shedding-moon",
        "appearance-home-bg-lantern-hill",
        "appearance-home-bg-ringed-giant",
        "appearance-home-bg-koi-pond",
        "appearance-home-bg-rain-on-glass",
        "appearance-home-bg-dotted-nebula",
        // Its picture is see-through too: what a system has behind it is not there.
        "appearance-home-bg-see-through",
        "appearance-home-pixels-bg-koi-pond",
        "appearance-home-ascii-bg-ringed-giant",
        "appearance-home-pixels-bg-picture",
        "appearance-home-ascii-bg-picture",
        "appearance-home-custom-rain",
        "appearance-home-custom-default",
        "appearance-home-custom-filter-none",
        "appearance-home-custom-filter-white",
        "appearance-home-custom-filter-warm",
        "appearance-home-custom-filter-plum",
        "appearance-home-custom-blur-gaussian",
        "appearance-home-custom-blur-lens",
        "appearance-home-custom-blur-lens-star",
        "appearance-home-custom-blur-directional",
        "appearance-home-custom-video",
    ] {
        add(name, Page::Home);
    }
}
