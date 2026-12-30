//! What opens is what was pressed, changing shape, and that again as it closes (appended to the scenario list), on made-up people:
//! - `morph-person`: a friend's row pressed on frame [`PRESS`], its window closed on frame [`BACK`];
//! - `morph-graph`: the friends' graph from its button, and back;
//! - `morph-graph-person`: someone's picture in the graph pressed, 200 frames later than the others;
//! - `morph-dialog`: Home's Options button and its dialog, and back.
//!
//! Run with `--sequence 200`: each frame is written, the one before the press to the one after the landing.

use super::{App, Scenario};
use crate::state::Snapshot;
use egui::{Event, Key, Modifiers, Pos2};

const NAMES: [&str; 4] = ["morph-person", "morph-graph", "morph-graph-person", "morph-dialog"];
/// The pointer is on it from here on, it is pressed, and Escape closes what it opened.
const POINTS: u32 = 60;
const PRESS: u32 = 90;
const BACK: u32 = 190;
const FRAMES: u32 = 280;

/// How much later all of it comes: the graph is there first.
fn later(name: &str) -> u32 {
    if name == "morph-graph-person" { 200 } else { 0 }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(home) = scenarios.iter().position(|s| s.name == "groups-home-several") else { return };
    for name in NAMES {
        let from = &scenarios[home];
        let (page, snapshot) = (from.page, from.snapshot.clone());
        scenarios.push(Scenario { name, page, snapshot, frames: later(name) + FRAMES, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, snapshot: &Snapshot, f: u32) {
    if !NAMES.contains(&name) {
        return;
    }
    if f == 0 {
        orbiters_ui::widgets::watch_controls();
        super::b1260_graph::stage(ctx, app, "graph-button", snapshot, 0);
    }
    if name.starts_with("morph-graph") && f == PRESS {
        super::b1260_graph::open(ctx, app, orbiters_core::friend_graph::made_up(223, 223, 9));
    }
}

fn place(ctx: &egui::Context, name: &str) -> Option<Pos2> {
    if name == "morph-graph-person" {
        // (Someone is there: `graph-friends-hover`.)
        let size = ctx.content_rect().size();
        return Some(egui::pos2(size.x * 0.5, size.y * 0.56));
    }
    let label = match name {
        "morph-person" => super::b1260_graph::list(1).friends.first()?.name.clone(),
        "morph-graph" => "Graph".to_string(),
        _ => "Options".to_string(),
    };
    orbiters_ui::widgets::control(ctx, &label).map(|(r, _)| r.center())
}

/// What the person does on frame `f`: the pointer on it, and Escape.
pub(super) fn act(ctx: &egui::Context, name: &str, f: u32) -> Vec<Event> {
    if !NAMES.contains(&name) {
        return Vec::new();
    }
    match f.saturating_sub(later(name)) {
        POINTS => place(ctx, name).map(Event::PointerMoved).into_iter().collect(),
        BACK => [true, false].map(|pressed| Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }).into(),
        _ => Vec::new(),
    }
}

/// Where it is pressed on frame `f`.
pub(super) fn press(ctx: &egui::Context, name: &str, f: u32) -> Option<Pos2> {
    // (The graph is put up with made-up friends, not by its button.)
    if f != later(name) + PRESS || !NAMES.contains(&name) || name == "morph-graph" {
        return None;
    }
    let at = place(ctx, name);
    if at.is_none() {
        eprintln!("{name}: what is pressed was not drawn");
    }
    at
}
