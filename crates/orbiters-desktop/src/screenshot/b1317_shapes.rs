//! `b1317-*` scenes: "Body shapes" in Home's "Customize": some of them changed, a search, while they are read, and an avatar whose project is
//! not on this computer. A made-up avatar with made-up shapes.

use super::{b1252_figure, b1252_home, Page, Scenario};
use crate::app::App;
use crate::home_character::from_file;
use orbiters_character::made_up::{character, dressed, Build};
use std::sync::Arc;

const SCENES: [&str; 8] = ["b1317-shapes", "b1317-shapes-light", "b1317-shapes-retro", "b1317-shapes-search", "b1317-shapes-none-found", "b1317-shapes-reading", "b1317-shapes-no-project", "b1317-shapes-end"];

const NAMES: [&str; 12] = ["Belly", "Chest size", "Claws long", "Ears folded", "Feet high heel", "Hips wide", "Legs thick", "Muzzle short", "Nails long", "Shoulders narrow", "Tail fluffy", "A very long name somebody once gave to the shape of a pair of paws"];

/// Two parts have a shape of one name that is not on as much in both; the rest is there by the hundred, as in many avatars.
fn made_up() -> Vec<(String, Option<String>, f32)> {
    let mut all: Vec<_> = NAMES.iter().map(|n| (n.to_string(), None, if *n == "Claws long" { 1.0 } else { 0.0 })).collect();
    all.extend([("Waist", "Body", 0.0), ("Waist", "Jacket", 0.3)].map(|(n, of, own)| (n.to_string(), Some(of.to_string()), own)));
    all.extend((1..=160).map(|i| (format!("Body shape {i:03}"), None, 0.0)));
    all.sort_by_key(|r| r.0.to_lowercase());
    all
}

/// Before frame `f` of a scene.
pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, f: u32) {
    if !name.starts_with("b1317-") {
        return;
    }
    if f == 0 {
        b1252_home::stage(ctx, app, name);
        let worn = from_file().unwrap_or_else(|| Arc::new(dressed(character(Build { fine: 2, ..Build::HUMAN }))));
        app.home_mut().character_mut().give(ctx, worn, orbiters_character::ANIMATIONS[0].id);
    }
    let home = app.home_mut();
    if (2..400).contains(&f) && !home.character_mut().ready() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    if f == 400 {
        let (clothes, host) = home.clothes_mut();
        clothes.open();
        clothes.shapes.open = true;
        match name {
            "b1317-shapes-reading" => host.stage_shapes(None, &[]),
            "b1317-shapes-no-project" => host.stage_no_shapes(),
            _ => host.stage_shapes(Some(made_up()), &[("Hips wide", 0.65), ("Claws long", 0.0), ("Tail fluffy", 0.4)]),
        }
        clothes.shapes.find = match name {
            "b1317-shapes-search" => "nail".into(),
            "b1317-shapes-none-found" => "wheels".into(),
            _ => String::new(),
        };
    }
    if f == 420 {
        // (Down to them; and in one to the last.)
        home.clothes_mut().0.goes_to(if name.ends_with("-end") { f32::MAX } else { 330.0 });
    }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(home) = scenarios.iter().find(|s| s.name == "b1252-lane").map(|s| s.snapshot.clone()) else { return };
    for name in SCENES {
        let mut snapshot = home.clone();
        let look = match name {
            "b1317-shapes-light" => "b1252-figure-light",
            "b1317-shapes-retro" => "b1252-figure-retro",
            _ => "b1252-figure",
        };
        snapshot.settings.appearance = b1252_figure::look(look, snapshot.settings.appearance.clone());
        scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: 520, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}
