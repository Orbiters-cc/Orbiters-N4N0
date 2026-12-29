//! `b1284-*` scenes (batch 1284): the bar under the avatar's feet on Home, its three parts at rest, with its avatar out, under the
//! mouse, on a light picture and in Retro, with what an animation adds under it, and while a game runs. Any size, any language.
//! Made-up avatars only.

use super::{b1252_figure, b1252_home, Scenario};
use crate::app::App;
use egui::{pos2, Rect};
use orbiters_character::made_up::{character, dressed, Build};
use std::sync::Arc;

const SCENES: [&str; 7] = ["b1284-bar", "b1284-bar-on", "b1284-bar-hover", "b1284-bar-light", "b1284-bar-on-light", "b1284-bar-retro", "b1284-bar-own"];

/// Before frame `f` of a scene.
pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, f: u32) {
    if !name.starts_with("b1284-") {
        return;
    }
    if f == 0 {
        orbiters_ui::widgets::watch_controls();
        b1252_home::stage(ctx, app, name);
        let worn = crate::home_character::from_file().unwrap_or_else(|| Arc::new(dressed(character(Build { fine: 2, ..Build::HUMAN }))));
        app.home_mut().character_mut().give(ctx, worn, if name.ends_with("own") { "best-friend" } else { orbiters_character::ANIMATIONS[0].id });
    }
    if (2..400).contains(&f) && !app.home_mut().character_mut().ready() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Over the middle part, near its slanted edge: that part alone lights.
pub(super) fn pointer(ctx: &egui::Context, name: &str) -> Option<egui::Pos2> {
    let part: Rect = (name == "b1284-bar-hover").then(|| orbiters_ui::widgets::control(ctx, crate::pages::home::figure::DESKTOP_SAYS))??.0;
    Some(pos2(part.right() + 2.0, part.top() + 4.0))
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(home) = scenarios.iter().find(|s| s.name == "b1252-lane").map(|s| s.snapshot.clone()) else { return };
    for name in SCENES {
        let mut snapshot = home.clone();
        snapshot.settings.home.on_desktop = name.starts_with("b1284-bar-on");
        let look = if name.ends_with("light") { "b1252-figure-light" } else if name.ends_with("retro") { "b1252-figure-retro" } else { "b1252-figure-glass" };
        snapshot.settings.appearance = b1252_figure::look(look, snapshot.settings.appearance.clone());
        scenarios.push(Scenario { name, page: super::Page::Home, snapshot, frames: 520, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}
