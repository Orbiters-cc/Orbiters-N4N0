//! `--only appearance`: Settings' Appearance (the default look, palettes, fonts, each background's still frame, the fonts of this
//! computer as a made-up list, a small window), and pages of the app under another look. `--appearance
//! <palette>[:<font>[:<background>[:<its colours>]]]` draws any scene in a look (`aurora:nunito:aero-shards`,
//! `orbiters:nunito:pattern-waves:accent`).

use super::{Page, Scenario};
use crate::app::App;
use crate::appearance::PALETTES;
use orbiters_core::appearance::{AppearanceSettings, Background};

/// What `--appearance` says.
pub(crate) fn parse(text: &str) -> Option<AppearanceSettings> {
    let mut parts = text.split(':');
    let mut a = AppearanceSettings::default();
    let palette = parts.next().unwrap_or_default();
    if !palette.is_empty() {
        PALETTES.iter().find(|p| p.name.eq_ignore_ascii_case(palette))?.apply(&mut a);
    }
    // No font named: the look's own (Nunito); named empty (`aurora::`), Orbiters' own face.
    if let Some(font) = parts.next() {
        a.font = font.to_string();
    }
    // A background named: drawn in the palette's own colours unless a fourth part names others (the default look's are the accent's).
    if let Some(id) = parts.next().filter(|b| !b.is_empty()) {
        a.background = background(id)?;
        a.background_colors = orbiters_core::appearance::BackgroundColors::Own;
    }
    // A fourth part: the colours the background is drawn in, as Settings names them in its file (`accent`, `aurora`...).
    if let Some(colors) = parts.next().filter(|c| !c.is_empty()) {
        a.background_colors = serde_json::from_value(serde_json::Value::String(colors.to_string())).ok()?;
    }
    Some(a)
}

fn background(id: &str) -> Option<Background> {
    if id == "picture" {
        return Some(Background::Picture);
    }
    crate::appearance::BACKGROUNDS.into_iter().find(|b| crate::appearance::scene(*b).id() == id)
}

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
    if let Some((_, id)) = rest.split_once("bg-") {
        a.background = background(id)?;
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
        r if r.starts_with("font-") || r == "fonts" => "appearance.font",
        "dark-accent" => "appearance.own-accent",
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

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let snapshot = scenarios[0].snapshot.clone();
    let mut add = |name: &'static str, page: Page| {
        let mut s = snapshot.clone();
        if let Some(a) = look_of(name) {
            s.settings.appearance = a;
        }
        scenarios.push(Scenario { name, page, snapshot: s, frames: 90, splash: false, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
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
    ] {
        add(name, Page::Home);
    }
}

#[cfg(test)]
mod tests {
    use super::parse;
    use orbiters_core::appearance::{Background, BackgroundColors, ACCENT};

    #[test]
    fn a_look_names_its_background_s_colours_too() {
        let a = parse("orbiters:nunito:pattern-waves:accent").unwrap();
        assert_eq!((a.accent, a.font.as_str(), a.background, a.background_colors), (ACCENT, "nunito", Background::PatternWaves, BackgroundColors::Accent));
        // Without the fourth part, the palette's own stay.
        assert_eq!(parse("orbiters:nunito:pattern-waves").unwrap().background_colors, BackgroundColors::Own);
        assert!(parse("orbiters:nunito:pattern-waves:no-such-colours").is_none());
    }
}
