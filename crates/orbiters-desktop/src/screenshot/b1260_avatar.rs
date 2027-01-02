//! `b1260-*` scenes (batch 1260): the avatar on Home where it cannot stand itself: its picture while a game runs, the picture VRChat has of it
//! while it is read or when a game ran first, an avatar no project here has, and "Which one is this avatar?" (its projects, then the
//! avatars in one); "Customize", with a part switched off, and with a long list of what is not worn in the game; and the mouse beside its face, then between its eyes. Made-up avatars, projects and pictures only.

use super::{b1252_figure, b1252_home, Page, Scenario};
use crate::app::App;
use crate::home_character::elsewhere::Line;
use crate::home_character::Said;
use crate::pages::home::copies::Picker;
use egui::{pos2, vec2, Rect};
use orbiters_character::made_up::{character, dressed, Build};
use orbiters_character::parts::{Is, Part};
use std::sync::Arc;

/// The avatar of the other computer's project, and what is said of it.
const ELSEWHERE: [(&str, Line); 8] = [
    ("b1260-elsewhere-coming", Line::Coming),
    ("b1260-elsewhere-playing", Line::Playing),
    ("b1260-elsewhere-update-there", Line::UpdateThere),
    ("b1260-elsewhere-update-here", Line::UpdateHere),
    ("b1260-elsewhere-unreadable", Line::Unreadable),
    ("b1260-elsewhere-not", Line::Not),
    ("b1260-elsewhere-long-coming", Line::Coming),
    ("b1260-elsewhere-long-not", Line::Not),
];

/// (`b1310-no-files`: the figure that stands in for an avatar without files here.)
const SCENES: [&str; 19] = ["b1310-no-files", "b1310-no-files-light", "b1260-forced", "b1260-resting", "b1260-resting-first", "b1260-reading", "b1260-nowhere", "b1260-which-project", "b1260-which-avatar", "b1260-customize", "b1260-customize-light", "b1260-customize-retro", "b1260-stares", "b1260-cross-eyed", "b1260-customize-long", "b1260-customize-long-light", "b1260-customize-long-retro", "b1260-customize-draw", "b1260-customize-draw-retro"];

const NO_FILES: &str = "b1310-no-files";

/// It stands there itself.
fn stands(name: &str) -> bool {
    [NO_FILES, "b1260-customize", "b1260-stares", "b1260-cross-eyed", "b1260-forced"].iter().any(|n| name.starts_with(n))
}

fn with_mouse(name: &str) -> bool {
    matches!(name, "b1260-stares" | "b1260-cross-eyed")
}

/// Where the mouse is in the scenes about it: beside its face, or right between its eyes, wherever its head goes.
pub(super) fn pointer(ctx: &egui::Context, app: &mut App, name: &str) -> Option<egui::Pos2> {
    let (at, half) = with_mouse(name).then(|| app.home_mut().character_mut().face(ctx)).flatten()?;
    Some(if name == "b1260-stares" { at + vec2(half * 1.9, -half * 0.9) } else { at })
}

/// What this avatar has beside what it wears: one worn that cannot be read, and many that are off in the game.
fn wardrobe(mut worn: Vec<Part>) -> Vec<Part> {
    let part = |name: &str, worn: bool, is: Is| Part { name: name.into(), key: name.into(), worn, is, told: false };
    worn.push(part("Scarf", true, Is::Unreadable));
    let off = ["Hair long", "Hair ponytail", "Hat", "Headphones", "Hoodie", "Jacket", "Rain coat", "Backpack", "Skirt", "Boots", "Gloves", "Mask", "Wings", "A very long name somebody once gave to a pair of striped stockings"];
    worn.extend(off.map(|name| part(name, false, Is::Named)));
    worn
}

/// Before frame `f` of a scene.
pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, f: u32) {
    if !name.starts_with("b1260-") && !name.starts_with(NO_FILES) {
        return;
    }
    if f == 0 {
        if name == "b1260-resting" {
            b1252_figure::stage(ctx, app, name);
        } else if stands(name) {
            b1252_home::stage(ctx, app, name);
            let worn = crate::home_character::from_file().unwrap_or_else(|| Arc::new(dressed(character(Build { fine: 2, ..Build::HUMAN }))));
            if name.starts_with(NO_FILES) {
                return app.home_mut().character_mut().stage_blank(ctx);
            }
            app.home_mut().character_mut().give(ctx, worn, if with_mouse(name) { "too-cool" } else if name.contains("-draw") { "hello-in-there" } else { orbiters_character::ANIMATIONS[0].id });
        } else {
            b1252_home::stage(ctx, app, name);
        }
    }
    let home = app.home_mut();
    if let Some((_, line)) = ELSEWHERE.iter().find(|e| e.0 == name && f == 0) {
        home.character_mut().stage_said(Said::Elsewhere(*line));
    }
    match (name, f) {
        ("b1260-resting", 2..400) if !home.character_mut().ready() => std::thread::sleep(std::time::Duration::from_millis(20)),
        ("b1260-forced", 0) => home.character_mut().stage_game(true),
        ("b1260-resting", 420) => home.character_mut().stage_game(true),
        ("b1260-resting-first", 0) => home.character_mut().stage_said(Said::Resting),
        ("b1260-reading", 0) => home.character_mut().stage_said(Said::Reading),
        ("b1260-nowhere" | "b1260-which-project" | "b1260-which-avatar", 0) => home.character_mut().stage_said(Said::Nowhere),
        ("b1260-which-project" | "b1260-which-avatar", 20) => {
            let from = Rect::from_min_size(pos2(420.0, 180.0), vec2(200.0, 150.0));
            home.wearing_mut().stage_picker(Picker::stand_in(ctx, "avtr_1", "Copper Fox", from, name.ends_with("avatar")));
        }
        (n, 2..400) if stands(n) && !home.character_mut().ready() => std::thread::sleep(std::time::Duration::from_millis(20)),
        (n, 400) if n.starts_with("b1260-customize") => {
            let (clothes, host) = home.clothes_mut();
            clothes.open();
            (clothes.shapes.open, clothes.logic) = Default::default();
            if n.contains("-long") {
                let all = wardrobe(host.parts().to_vec());
                let hat = all.iter().find(|p| p.name == "Hat").cloned();
                host.stage_parts(all);
                host.switch(hat.as_ref(), true);
            }
            if let Some(p) = host.parts().iter().find(|p| p.name == "Glasses").cloned() {
                host.switch(Some(&p), false);
            }
        }
        _ => {}
    }
}

/// One other computer of the person's, which the avatar worn comes from.
fn comes_from(snap: &mut crate::state::Snapshot, computer: &str) {
    snap.devices.devices = serde_json::from_value(serde_json::json!([{ "id": "other", "name": computer, "platform": "windows" }])).unwrap_or_default();
    let of = serde_json::json!({ "avatar": "avtr_1", "device": "other", "stage": "Coming", "why": null, "version": null, "folder": null, "done": 0, "total": 0 });
    snap.devices.avatar = serde_json::from_value(of).ok();
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(home) = scenarios.iter().find(|s| s.name == "b1252-lane").map(|s| s.snapshot.clone()) else { return };
    for name in SCENES.into_iter().chain(ELSEWHERE.map(|e| e.0)) {
        let mut snapshot = home.clone();
        if name.starts_with("b1260-elsewhere") {
            comes_from(&mut snapshot, if name.contains("-long-") { "The very old computer under the stairs that nobody dares to turn off" } else { "Desk upstairs" });
        }
        snapshot.settings.home.force_show = name == "b1260-forced";
        // (It looks at the mouse only where it moves.)
        snapshot.settings.reduce_motion &= !with_mouse(name);
        snapshot.settings.appearance = b1252_figure::look(&name.replace("b1260-customize", "b1252-figure").replace(NO_FILES, "b1252-figure").replace("-long", "").replace("-draw", ""), snapshot.settings.appearance.clone());
        scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: if name == "b1260-resting" || with_mouse(name) { 900 } else if stands(name) { 520 } else { 90 }, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}
