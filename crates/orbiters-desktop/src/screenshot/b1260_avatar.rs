//! `b1260-*` scenes (batch 1260): the avatar on Home where it cannot stand itself: its picture while a game runs, the picture VRChat has of it
//! while it is read or when a game ran first, an avatar no project here has, and "Which one is this avatar?" (its projects, then the
//! avatars in one). Made-up avatars, projects and pictures only.

use super::{b1252_figure, b1252_home, Page, Scenario};
use crate::app::App;
use crate::home_character::Said;
use crate::pages::home::copies::Picker;
use egui::{pos2, vec2, Rect};

const SCENES: [&str; 6] = ["b1260-resting", "b1260-resting-first", "b1260-reading", "b1260-nowhere", "b1260-which-project", "b1260-which-avatar"];

/// Before frame `f` of a scene.
pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, f: u32) {
    if !name.starts_with("b1260-") {
        return;
    }
    if f == 0 {
        if name == "b1260-resting" {
            b1252_figure::stage(ctx, app, name);
        } else {
            b1252_home::stage(ctx, app, name);
        }
    }
    let home = app.home_mut();
    match (name, f) {
        ("b1260-resting", 2..400) if !home.character_mut().ready() => std::thread::sleep(std::time::Duration::from_millis(20)),
        ("b1260-resting", 420) => home.character_mut().stage_game(true),
        ("b1260-resting-first", 0) => home.character_mut().stage_said(Said::Resting),
        ("b1260-reading", 0) => home.character_mut().stage_said(Said::Reading),
        ("b1260-nowhere" | "b1260-which-project" | "b1260-which-avatar", 0) => home.character_mut().stage_said(Said::Nowhere),
        ("b1260-which-project" | "b1260-which-avatar", 20) => {
            let from = Rect::from_min_size(pos2(420.0, 180.0), vec2(200.0, 150.0));
            home.wearing_mut().stage_picker(Picker::stand_in(ctx, "avtr_1", "Copper Fox", from, name.ends_with("avatar")));
        }
        _ => {}
    }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(home) = scenarios.iter().find(|s| s.name == "b1252-lane").map(|s| s.snapshot.clone()) else { return };
    for name in SCENES {
        scenarios.push(Scenario { name, page: Page::Home, snapshot: home.clone(), frames: if name == "b1260-resting" { 520 } else { 90 }, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}
