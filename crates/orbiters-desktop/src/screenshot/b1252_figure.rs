//! `b1252-figure-*` scenes (batch 1252): an avatar made up in code standing on Home as the worn one does, drawn by the real view
//! and lit by the window's background: Glass (the default look), a light picture, a warm one, a strong accent on a plain ground,
//! a moving scene, and Retro. `ORBITERS_SHOW_CHARACTER=<file>` puts a character read from a project in its place,
//! `ORBITERS_SHOT_ANIMATION=<id>` plays another animation, `--extend <frames>` goes on with it.

use super::{b1252_home, Page, Scenario};
use crate::app::App;
use orbiters_character::made_up::{character, Build};
use orbiters_core::appearance::{AppearanceSettings, Background, WindowTheme};
use std::sync::Arc;

const SCENES: [&str; 25] = [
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
    // Where one draws what it draws on the glass, and chooses who it holds.
    "b1252-figure-own-draw",
    "b1252-figure-own-draw-light",
    "b1252-figure-own-draw-retro",
    "b1252-figure-own-model",
    "b1252-figure-own-model-retro",
    "b1252-figure-own-blank",
    // What comes out of its hat: its own things, and two models.
    "b1252-figure-own-hat-none",
    "b1252-figure-own-hat",
    "b1252-figure-own-hat-retro",
    // The gallery where nothing moves, and says why.
    "b1252-figure-gallery-still",
    // What it catches, and the picture on its phone.
    "b1252-figure-own-catch",
    "b1252-figure-own-phone-none",
    "b1252-figure-own-phone",
];

/// A cat's face, as a person would draw it.
fn cat() -> Vec<Vec<[f32; 2]>> {
    let arc = |x: f32, y: f32, rx: f32, ry: f32, from: f32, to: f32| (0..=36).map(|i| {
        let a = from + (to - from) * i as f32 / 36.0;
        [x + rx * a.cos(), y + ry * a.sin()]
    }).collect::<Vec<_>>();
    let to = |a: [f32; 2], b: [f32; 2]| (0..=8).map(|i| [a[0] + (b[0] - a[0]) * i as f32 / 8.0, a[1] + (b[1] - a[1]) * i as f32 / 8.0]).collect::<Vec<_>>();
    let ear = |side: f32| [to([0.5 + 0.34 * side, 0.42], [0.5 + 0.31 * side, 0.12]), to([0.5 + 0.31 * side, 0.12], [0.5 + 0.10 * side, 0.27])].concat();
    vec![arc(0.5, 0.56, 0.36, 0.31, -2.0, 4.35), ear(-1.0), ear(1.0), to([0.37, 0.47], [0.37, 0.54]), to([0.63, 0.47], [0.63, 0.54]), [arc(0.43, 0.65, 0.07, 0.06, 3.0, 0.0), arc(0.57, 0.65, 0.07, 0.06, 3.14, 0.1)].concat()]
}

/// A bear of balls, as somebody's own model file.
fn bear() -> std::path::PathBuf {
    let (mut points, mut faces, mut from) = (String::new(), String::new(), 1);
    let mut ball = |stuff: &str, c: [f32; 3], r: [f32; 3]| {
        use std::fmt::Write;
        let (across, down) = (28usize, 16usize);
        let _ = writeln!(faces, "usemtl {stuff}");
        for y in 0..=down {
            for x in 0..across {
                let (a, b) = (std::f32::consts::TAU * x as f32 / across as f32, std::f32::consts::PI * y as f32 / down as f32);
                let _ = writeln!(points, "v {} {} {}", c[0] + r[0] * b.sin() * a.cos(), c[1] + r[1] * b.cos(), c[2] + r[2] * b.sin() * a.sin());
                if y < down {
                    let at = |x: usize, y: usize| from + y * across + x % across;
                    let _ = writeln!(faces, "f {} {} {} {}", at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1));
                }
            }
        }
        from += (down + 1) * across;
    };
    ball("fur", [0.0, 0.42, 0.0], [0.30, 0.36, 0.25]);
    ball("light", [0.0, 0.42, 0.10], [0.20, 0.25, 0.19]);
    ball("fur", [0.0, 0.98, 0.02], [0.27, 0.25, 0.24]);
    ball("light", [0.0, 0.92, 0.22], [0.12, 0.09, 0.09]);
    ball("dark", [0.0, 0.96, 0.31], [0.04, 0.03, 0.03]);
    for s in [-1.0, 1.0] {
        ball("fur", [0.21 * s, 1.18, 0.0], [0.10, 0.10, 0.06]);
        ball("dark", [0.10 * s, 1.04, 0.235], [0.028, 0.032, 0.02]);
        ball("fur", [0.33 * s, 0.56, 0.06], [0.10, 0.20, 0.10]);
        ball("fur", [0.20 * s, 0.10, 0.14], [0.12, 0.12, 0.20]);
    }
    let dir = orbiters_core::paths::stand_ins().join("models");
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("bear.mtl"), "newmtl fur\nKd 0.62 0.38 0.20\nnewmtl light\nKd 0.90 0.74 0.52\nnewmtl dark\nKd 0.05 0.04 0.04\n");
    let _ = std::fs::write(dir.join("Bear.obj"), format!("mtllib bear.mtl\n{points}{faces}"));
    dir.join("Bear.obj")
}

/// A bright day as somebody's own picture, wider than a phone.
fn holiday() -> std::path::PathBuf {
    let dir = orbiters_core::paths::stand_ins().join("models");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("Holiday.png");
    let _ = image::RgbImage::from_fn(1200, 800, |x, y| image::Rgb(day(0.36 + 0.5 * x as f32 / 1200.0, y as f32 / 800.0).map(|c| c.clamp(0.0, 255.0) as u8))).save(&path);
    path
}

/// Before frame `f` of a scene with one of the two panels: opened, drawn on or given a model.
pub(super) fn own(ctx: &egui::Context, app: &mut App, name: &str, f: u32) {
    let Some(which) = name.strip_prefix("b1252-figure-own-") else { return };
    let (state, host) = app.home_mut().clothes_mut();
    use crate::home_character::own::Whose;
    let whose = [Whose::Friend, Whose::Hat(0), Whose::Hat(1), Whose::Catch(0), Whose::Phone];
    if whose.iter().any(|w| host.own().coming(*w).is_some()) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    match (f, which.starts_with("model")) {
        (400, _) if which.starts_with("hat") => {
            state.open();
            if which != "hat-none" {
                host.bring(ctx, Whose::Hat(0), bear());
                host.bring(ctx, Whose::Hat(1), bear());
            }
        }
        (400, _) if which == "catch" => {
            state.open();
            host.bring(ctx, Whose::Catch(0), bear());
        }
        (400, _) if which.starts_with("phone") => {
            state.open();
            if which == "phone" {
                host.bring(ctx, Whose::Phone, holiday());
            }
        }
        (430, _) if ["hat", "catch", "phone"].iter().any(|n| which.starts_with(n)) => {}
        (400, true) => {
            state.open();
            host.bring(ctx, Whose::Friend, bear());
        }
        (400, false) => state.open(),
        (430, false) if which != "blank" => state.own.drawn(cat()),
        _ => {}
    }
}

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

pub(super) fn look(name: &str, usual: AppearanceSettings) -> AppearanceSettings {
    let own = |picture: Option<String>| AppearanceSettings { background: Background::Picture, picture: picture.unwrap_or_default(), ..usual.clone() };
    match name.replace("-gallery", "").replace("-own-draw", "").replace("-own-model", "").replace("-own-hat", "").replace("-own-catch", "").replace("-own-phone", "").as_str() {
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
        // (Until it stands there, and its picture after it.)
        "b1260-resting" => 120,
        n if n.contains("-gallery") => 60,
        n if n.starts_with("b1252-figure") || n.starts_with("b1252-real") || n.starts_with("b1284-bar") || n.starts_with("b1292-still") || n.starts_with("b1306-hand") => 8,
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
    let animation = animation.as_deref().unwrap_or(match name {
        n if n.contains("-own-model") => "best-friend",
        n if n.contains("-own-hat") => "magic-hat",
        n if n.contains("-own-catch") => "pond-angler",
        n if n.contains("-own-phone") => "eyes-on-phone",
        n if n.contains("-own-") => "hello-in-there",
        _ => orbiters_character::ANIMATIONS[0].id,
    });
    app.home_mut().character_mut().give(ctx, crate::home_character::from_file().unwrap_or_else(|| Arc::new(character(Build { fine: 2, ..build }))), animation);
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(home) = scenarios.iter().find(|s| s.name == "b1252-lane").map(|s| s.snapshot.clone()) else { return };
    for name in SCENES {
        let mut snapshot = home.clone();
        snapshot.settings.appearance = look(name, snapshot.settings.appearance.clone());
        snapshot.settings.reduce_motion |= name.ends_with("-still");
        // (Until it stands there, and a moment more.)
        scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: if name.contains("gallery") { 640 } else if name.contains("-own-") { 780 } else { 480 }, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}
