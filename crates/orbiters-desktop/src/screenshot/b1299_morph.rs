//! What opens is what was pressed, changing shape, and that again as it closes (appended to the scenario list), on made-up people:
//! - `morph-person`: a friend's row pressed on frame [`PRESS`], its window closed on frame [`BACK`];
//! - `morph-graph`: the friends' graph from its button, and back;
//! - `morph-graph-person`: someone's picture in the graph pressed, 200 frames later than the others;
//! - `morph-dialog`: Home's Options button and its dialog, and back;
//! - `morph-person-next`, `gallery-morph-next`: another row, another picture of Photos & captures, pressed [`NEXT`] frames after the first
//!   one's window was closed, while that is still on its way back.
//!
//! Run with `--sequence 200`: each frame is written, the one before the press to the one after the landing.

use super::{App, Page, Scenario};
use crate::state::Snapshot;
use egui::{Event, Key, Modifiers, Pos2};

const NAMES: [&str; 6] = ["morph-person", "morph-graph", "morph-graph-person", "morph-dialog", "morph-person-next", PICTURES];
const PICTURES: &str = "gallery-morph-next";
/// The pointer is on it from here on, it is pressed, and Escape closes what it opened.
const POINTS: u32 = 60;
const PRESS: u32 = 90;
const BACK: u32 = 190;
const FRAMES: u32 = 280;
const NEXT: u32 = 10;
/// How many frames before that press the pointer is there, as a hand's is: a press is for what lay under the pointer in the frame before it.
const AHEAD: u32 = 4;

/// How much later all of it comes: the graph is there first.
fn later(name: &str) -> u32 {
    if name == "morph-graph-person" { 200 } else { 0 }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(home) = scenarios.iter().position(|s| s.name == "groups-home-several") else { return };
    for name in NAMES {
        let from = &scenarios[home];
        let (page, snapshot) = (if name == PICTURES { Page::Sessions } else { from.page }, from.snapshot.clone());
        scenarios.push(Scenario { name, page, snapshot, frames: later(name) + FRAMES, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, snapshot: &Snapshot, f: u32) {
    if !NAMES.contains(&name) {
        return;
    }
    if f == 0 && name != PICTURES {
        orbiters_ui::widgets::watch_controls();
        super::b1260_graph::stage(ctx, app, "graph-button", snapshot, 0);
    }
    if name.starts_with("morph-graph") && f == PRESS {
        super::b1260_graph::open(ctx, app, orbiters_core::friend_graph::made_up(223, 223, 9));
    }
}

/// Photos & captures' part, after the page's own staging: made-up pictures.
pub(super) fn gallery(gallery: &mut crate::pages::gallery::State, name: &str, f: u32) {
    if name == PICTURES && (f == 0 || f == 45) {
        gallery.stage_extra(super::gallery_layouts::entries(&pictures()));
        gallery.stage_layout(orbiters_core::settings::GalleryLayout::Rows);
    }
}

fn pictures() -> std::path::PathBuf {
    orbiters_core::paths::stand_ins().join("gallery-fixture")
}

/// What is pressed while the first one's window goes back.
fn next(ctx: &egui::Context, app: &mut App, name: &str) -> Option<Pos2> {
    if name == PICTURES {
        return picture(app, "shape-2-720x720.png");
    }
    // (The lowest row in view: the window has left it by then.)
    let seen = ctx.content_rect().shrink(40.0);
    let rows = super::b1260_graph::list(223).friends;
    rows.iter().skip(1).filter_map(|friend| orbiters_ui::widgets::control(ctx, &friend.name)).map(|(r, _)| r.center()).filter(|at| seen.contains(*at)).max_by(|a, b| a.y.total_cmp(&b.y))
}

fn picture(app: &mut App, file: &str) -> Option<Pos2> {
    app.sessions_mut().gallery_mut().card_at(&pictures().join(file).to_string_lossy()).map(|r| r.center())
}

fn place(ctx: &egui::Context, app: &mut App, name: &str) -> Option<Pos2> {
    if name == PICTURES {
        return picture(app, "shape-0-960x540.png");
    }
    if name == "morph-graph-person" {
        // (Someone is there: `graph-friends-hover`.)
        let size = ctx.content_rect().size();
        return Some(egui::pos2(size.x * 0.5, size.y * 0.56));
    }
    let label = match name {
        "morph-person" | "morph-person-next" => super::b1260_graph::list(1).friends.first()?.name.clone(),
        "morph-graph" => "Graph".to_string(),
        _ => "Options".to_string(),
    };
    orbiters_ui::widgets::control(ctx, &label).map(|(r, _)| r.center())
}

/// What the person does on frame `f`: the pointer on it, and Escape.
pub(super) fn act(ctx: &egui::Context, app: &mut App, name: &str, f: u32) -> Vec<Event> {
    if !NAMES.contains(&name) {
        return Vec::new();
    }
    match f.saturating_sub(later(name)) {
        POINTS => place(ctx, app, name).map(Event::PointerMoved).into_iter().collect(),
        f if f == BACK + NEXT - AHEAD && name.ends_with("-next") => next(ctx, app, name).map(Event::PointerMoved).into_iter().collect(),
        BACK => [true, false].map(|pressed| Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }).into(),
        _ => Vec::new(),
    }
}

/// Where it is pressed on frame `f`.
pub(super) fn press(ctx: &egui::Context, app: &mut App, name: &str, f: u32) -> Option<Pos2> {
    // (The graph is put up with made-up friends, not by its button.)
    if !NAMES.contains(&name) || name == "morph-graph" {
        return None;
    }
    let at = match f.checked_sub(later(name))? {
        PRESS => place(ctx, app, name),
        f if f == BACK + NEXT && name.ends_with("-next") => next(ctx, app, name),
        _ => return None,
    };
    if at.is_none() {
        eprintln!("{name}: what is pressed was not drawn");
    }
    at
}
