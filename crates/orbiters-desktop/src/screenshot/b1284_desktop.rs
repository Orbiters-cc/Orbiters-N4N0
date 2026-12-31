//! `b1284-*` scenes (batch 1284): the bar under the avatar's feet on Home, its three parts at rest, with its avatar out, under the
//! mouse, beside a game, under heavy load, on a light picture and in Retro, with what an animation adds under it, and while the headset has it. Any size, any language.
//! Made-up avatars only.

use super::{b1252_figure, b1252_home, Scenario};
use crate::app::App;
use egui::Rect;
use orbiters_character::made_up::{character, dressed, Build};
use std::sync::Arc;

const SCENES: [&str; 20] = ["b1284-bar", "b1284-bar-on", "b1284-bar-hover", "b1284-bar-light", "b1284-bar-on-light", "b1284-bar-retro", "b1284-bar-own", "b1284-bar-on-game", "b1284-bar-fell", "b1284-bar-on-play", "b1284-bar-on-busy", "b1284-bar-on-busy-seen", "b1284-bar-waits-busy", "b1284-bar-waits-coming", "b1284-bar-waits-headset", "b1284-bar-waits-full", "b1284-bar-waits-full-play", "b1284-bar-waits-coming-light", "b1284-bar-stayed", "b1284-bar-on-headset"];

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
    if (2..400).contains(&f) && !app.home_mut().character_mut().ready() && !app.home_mut().character_mut().is_out() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Over the desktop's part: it alone lights, and says what it does.
pub(super) fn pointer(ctx: &egui::Context, name: &str) -> Option<egui::Pos2> {
    let part: Rect = (name == "b1284-bar-hover").then(|| orbiters_ui::widgets::control(ctx, crate::pages::home::figure::DESKTOP_SAYS))??.0;
    Some(part.center())
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(home) = scenarios.iter().find(|s| s.name == "b1252-lane").map(|s| s.snapshot.clone()) else { return };
    for name in SCENES {
        let mut snapshot = home.clone();
        let out = name.starts_with("b1284-bar-on");
        // (The computer is busy: out there, seen all the same, and not out yet.)
        snapshot.buddy.heavy = name.contains("busy");
        snapshot.settings.home.force_show = name.ends_with("busy-seen") || name.ends_with("full-play");
        // (And sent out, but not there yet: what of that Home says.)
        let waits = name.starts_with("b1284-bar-waits");
        snapshot.settings.home.on_desktop = out || waits;
        snapshot.buddy.held = name.contains("waits-full").then_some(crate::state::BuddyHeld::Full);
        snapshot.buddy.stage = if out && !name.ends_with("headset") { crate::state::BuddyStage::Out } else { crate::state::BuddyStage::In };
        snapshot.buddy.stayed = name.ends_with("stayed");
        snapshot.buddy.fell = name.ends_with("fell") || snapshot.buddy.stayed;
        // (In the headset; and beside a game on the display.)
        snapshot.steamvr.running = name.ends_with("game") || name.ends_with("headset");
        snapshot.buddy.game = name.ends_with("game") || name.ends_with("play");
        snapshot.vrchat.running = snapshot.buddy.game;
        let look = if name.ends_with("light") { "b1252-figure-light" } else if name.ends_with("retro") { "b1252-figure-retro" } else { "b1252-figure-glass" };
        snapshot.settings.appearance = b1252_figure::look(look, snapshot.settings.appearance.clone());
        scenarios.push(Scenario { name, page: super::Page::Home, snapshot, frames: 520, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}
