//! `b1252-figure-*` scenes (batch 1252): an avatar made up in code standing on Home as the worn one does, drawn by the real view
//! and lit by the window's background: Glass (the default look), a light picture, a warm one, a strong accent on a plain ground,
//! a moving scene, and Retro. `ORBITERS_SHOW_CHARACTER=<file>` puts a character read from a project in its place,
//! `ORBITERS_SHOT_ANIMATION=<id>` plays another animation, `--extend <frames>` goes on with it.

use super::{b1252_home, Page, Scenario};
use crate::app::App;
use orbiters_character::made_up::{character, Build};
use orbiters_core::appearance::{AppearanceSettings, Background, WindowTheme};
use std::sync::Arc;

const SCENES: [&str; 12] = [
    "b1252-figure-glass",
    "b1252-figure-light",
    "b1252-figure-warm",
    "b1252-figure-accent",
    "b1252-figure-scene",
    "b1252-figure-retro",
    "b1252-figure-human",
    "b1252-figure-small",
    // The gallery of animations beside it, with a picture of it in each.
    "b1252-figure-gallery",
    "b1252-figure-gallery-light",
    "b1252-figure-gallery-warm",
    "b1252-figure-gallery-retro",
];

/// A made-up picture of one's own, kept as the app keeps a chosen one: its name.
fn picture(name: &str, at: impl Fn(f32, f32) -> [f32; 3]) -> Option<String> {
    let dir = orbiters_core::paths::stand_ins().join("appearance");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(name);
    let (w, h) = (1920u32, 1080u32);
    let image = image::RgbImage::from_fn(w, h, |x, y| image::Rgb(at(x as f32 / w as f32, y as f32 / h as f32).map(|c| c.clamp(0.0, 255.0) as u8)));
    image.save(&path).ok()?;
    crate::wallpaper_picture::keep(&path).ok()
}

/// A bright day: pale sky with the sun at the upper right, over sand.
fn day(u: f32, v: f32) -> [f32; 3] {
    let sun = (-((u - 0.86).powi(2) + ((v - 0.18) * 0.56).powi(2)) / 0.02).exp();
    let shore = 0.70 + 0.01 * (u * 9.0).sin();
    let c = if v > shore { [232.0, 214.0 - 20.0 * (v - shore), 182.0] } else { [168.0 + 60.0 * v, 206.0 + 26.0 * v, 238.0] };
    [c[0] + 80.0 * sun, c[1] + 60.0 * sun, c[2] + 20.0 * sun]
}

/// A room in the evening: a lamp at the left, dark wood.
fn room(u: f32, v: f32) -> [f32; 3] {
    let lamp = (-((u - 0.12).powi(2) + ((v - 0.35) * 0.56).powi(2)) / 0.035).exp();
    let wood = 0.8 + 0.2 * (v * 60.0 + (u * 5.0).sin()).sin();
    let c = if v > 0.78 { [70.0 * wood, 40.0 * wood, 24.0 * wood] } else { [58.0, 30.0, 26.0] };
    [c[0] + 215.0 * lamp, c[1] + 140.0 * lamp, c[2] + 60.0 * lamp]
}

fn look(name: &str, usual: AppearanceSettings) -> AppearanceSettings {
    let own = |picture: Option<String>| AppearanceSettings { background: Background::Picture, picture: picture.unwrap_or_default(), ..usual.clone() };
    match name.replace("-gallery", "").as_str() {
        "b1252-figure-light" => own(picture("day.png", day)),
        "b1252-figure-warm" => own(picture("room.png", room)),
        "b1252-figure-accent" => AppearanceSettings { background: Background::None, accent: [255, 40, 160], ..usual },
        "b1252-figure-scene" => crate::appearance::parse("ember::gradient-waves").unwrap_or(usual),
        "b1252-figure-retro" => AppearanceSettings { theme: Some(WindowTheme::Retro), ..usual },
        _ => usual,
    }
}

/// How many of a scene's last frames are painted before its picture: the real view reads its light from those, and the gallery's
/// pictures, which stand in that light, come after it and fade in.
pub(super) fn painted(name: &str) -> u32 {
    match name {
        n if n.contains("-gallery") => 60,
        n if n.starts_with("b1252-figure") || n.starts_with("b1252-real") => 8,
        _ => 0,
    }
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str) {
    b1252_home::stage(ctx, app, name);
    let build = match name {
        "b1252-figure-human" => Build::HUMAN,
        "b1252-figure-small" => Build::SMALL,
        _ => Build::DIGITIGRADE,
    };
    let animation = std::env::var("ORBITERS_SHOT_ANIMATION").ok();
    let animation = animation.as_deref().unwrap_or(orbiters_character::ANIMATIONS[0].id);
    app.home_mut().character_mut().give(ctx, crate::home_character::from_file().unwrap_or_else(|| Arc::new(character(Build { fine: 2, ..build }))), animation);
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(home) = scenarios.iter().find(|s| s.name == "b1252-lane").map(|s| s.snapshot.clone()) else { return };
    for name in SCENES {
        let mut snapshot = home.clone();
        snapshot.settings.appearance = look(name, snapshot.settings.appearance.clone());
        // (Until it stands there, and a moment more.)
        scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: if name.contains("gallery") { 640 } else { 480 }, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}
