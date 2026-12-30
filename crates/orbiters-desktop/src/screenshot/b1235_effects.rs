//! Batch 1235: the closing effects' page of the menus in a headset (`--only b1235-closing-sheet`, in every language) and their row in the window's
//! settings (`b1235-closing-*`), their small pictures drawn by the real shaders.

use super::{orbit, App, Page, Scenario};
use crate::closing_look::preview::{Colours, Previews};
use crate::overlay::orbit::panels::{Facts, Sheet};
use crate::overlay::Canvas;
use orbiters_core::settings::{ClosingEffect, MenuLook, OrbitSettings};
use std::path::Path;

/// The page's pictures as they rest, in `facts`: the textures are kept as long as the page is painted.
pub(super) fn pictures(canvas: &Canvas, facts: &mut Facts) -> Vec<egui::TextureHandle> {
    let colours = Colours { fire: facts.orbit.closing_color, accent: crate::closing_look::menus_color(&facts.orbit) };
    let mut previews = Previews::default();
    let since = std::time::Instant::now();
    while !previews.settled() && since.elapsed().as_secs() < 20 {
        previews.turn(std::time::Instant::now(), None, facts.orbit.closing, colours, 1.5, true);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let mut kept = Vec::new();
    for (n, effect) in ClosingEffect::ALL.into_iter().enumerate() {
        let Some(image) = previews.picture(effect) else { continue };
        let texture = canvas.ctx().load_texture("closing", egui::ColorImage::clone(image), egui::TextureOptions::LINEAR);
        facts.closing.pictures[n] = Some(texture.id());
        kept.push(texture);
    }
    kept
}

pub(super) fn sheets(out: &Path) -> anyhow::Result<()> {
    let hd = egui::vec2(1920.0, 1080.0);
    let page = |sheet, title: &str, orbit| Facts { sheet: Some(sheet), sheet_title: title.into(), beside_wing: true, orbit, ..Default::default() };
    for (language, tag) in orbiters_i18n::Language::ALL.map(|l| (l, l.tag())) {
        orbiters_i18n::set_language(language);
        let fire = OrbitSettings { closing: ClosingEffect::Fire, ..Default::default() };
        orbit::qm_scene(&format!("b1235-closing-sheet-{tag}"), out, hd, &page(Sheet::Closing, crate::closing_look::TITLE, fire), None, Some(Sheet::Closing))?;
        orbit::qm_scene(&format!("b1235-closing-way-{tag}"), out, hd, &page(Sheet::Settings, "Settings", fire), None, Some(Sheet::Settings))?;
    }
    orbiters_i18n::set_language(orbiters_i18n::Language::En);
    let violet = OrbitSettings { closing: ClosingEffect::Dust, closing_color: OrbitSettings::FIRES[3], accent: [255, 120, 180], ..Default::default() };
    orbit::qm_scene("b1235-closing-sheet-violet", out, hd, &page(Sheet::Closing, crate::closing_look::TITLE, violet), None, Some(Sheet::Closing))?;
    let retro = OrbitSettings { theme: MenuLook::Retro, ..Default::default() };
    crate::overlay::orbit::panels::set_style(&retro);
    orbit::qm_scene("b1235-closing-sheet-retro", out, hd, &page(Sheet::Closing, crate::closing_look::TITLE, retro), None, Some(Sheet::Closing))?;
    orbit::qm_scene("b1235-closing-way-retro", out, hd, &page(Sheet::Settings, "Settings", retro), None, Some(Sheet::Settings))?;
    crate::overlay::orbit::panels::set_style(&OrbitSettings::default());
    Ok(())
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    for (name, closing) in [("b1235-closing-none", ClosingEffect::None), ("b1235-closing-fire", ClosingEffect::Fire), ("b1235-closing-planes", ClosingEffect::Planes)] {
        let mut snapshot = base.clone();
        snapshot.settings.orbit.closing = closing;
        // Still, so that each rests on its picture.
        snapshot.settings.reduce_motion = false;
        scenarios.push(Scenario { name, page: Page::Settings, snapshot, frames: 160, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

pub(super) fn stage(app: &mut App, name: &str, now: f64) -> bool {
    if !name.starts_with("b1235-closing") {
        return false;
    }
    app.open_settings("vr.closing", now);
    app.settings_mut().quietly();
    true
}
