//! Batch 1292: where the hand player's video is seen, said under it on Home with the button for the missing step; the Explorer points before
//! their first answer; and the avatar on Home standing still, with the line that says why (`b1292-still-*`), in the gallery of animations too.

use super::{Page, Scenario};
use crate::app::App;
use crate::pages::home::{figure, still_line};
use orbiters_core::settings::StillBy;
use orbiters_n4n0::hand::HandStatus;

const VIDEO: &str = "aqz-KE-bpKQ";
const TITLE: &str = "Big Buck Bunny";
/// The Explorer points' window before Orbiters' very first answer.
const POINTS: &str = "b1292-points-first";

/// What asks for less motion in each scene (`here`, `system`, `battery`), and whether on a Mac.
const STILL: [(&str, [bool; 3], bool); 8] = [
    ("b1292-still-windows", [false, true, false], false),
    ("b1292-still-mac", [false, true, false], true),
    ("b1292-still-here", [true, false, false], false),
    ("b1292-still-battery", [false, false, true], false),
    ("b1292-still-closed", [false, true, false], false),
    ("b1292-still-played", [false, true, false], false),
    ("b1292-still-gallery", [false, true, false], false),
    ("b1292-still-gallery-played", [false, true, false], false),
];

pub(super) fn append_still(scenarios: &mut Vec<Scenario>) {
    if let Some(waiting) = scenarios.iter().find(|s| s.name == "launcher-points-waiting").map(|s| s.snapshot.clone()) {
        scenarios.push(Scenario { name: POINTS, page: Page::Home, snapshot: waiting, frames: 130, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
    let Some(home) = scenarios.iter().find(|s| s.name == "b1252-lane").map(|s| s.snapshot.clone()) else { return };
    for (name, ..) in STILL {
        let mut snapshot = home.clone();
        snapshot.settings.home.moves_anyway.system = name.ends_with("-played");
        snapshot.settings.home.still_told.system = name.ends_with("-closed");
        let frames = if name.contains("-gallery") { 640 } else { 520 };
        scenarios.push(Scenario { name, page: Page::Home, snapshot, frames, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios.iter().find(|s| s.name == "home-results").unwrap_or(&scenarios[0]).snapshot.clone();
    let mut desktop = base;
    desktop.vrchat.running = true;
    desktop.settings.osc.enabled = true;
    desktop.osc.vrchat_silent = false;
    desktop.steamvr.running = false;
    (desktop.n4n0.avatar_id, desktop.n4n0.avatar_read, desktop.n4n0.prop_sync) = (Some("avtr_00000000-0000-4000-8000-000000000001".into()), true, Some(8));
    (desktop.n4n0.player, desktop.n4n0.player_open, desktop.n4n0.desktop_mode) = (true, true, true);
    desktop.n4n0.hand = Some(HandStatus { video: VIDEO.into(), title: TITLE.into(), mine: true, shared: true, viewers: 2, ..Default::default() });
    let mut world = desktop.clone();
    if let Some(hand) = world.n4n0.hand.as_mut() {
        hand.mine = false;
    }
    let mut bare = desktop.clone();
    (bare.n4n0.prop_sync, bare.n4n0.player, bare.n4n0.hand) = (None, false, None);
    let mut osc = desktop.clone();
    osc.osc.vrchat_silent = true;
    let mut osc_here = desktop.clone();
    osc_here.settings.osc.enabled = false;
    let mut closed = desktop.clone();
    closed.n4n0.player_open = false;
    let mut vr = desktop.clone();
    (vr.n4n0.desktop_mode, vr.steamvr.running) = (false, true);
    let mut mac = desktop.clone();
    mac.launcher.desktop_game = Some(1);
    let scenes = [
        ("b1292-player-desktop", desktop),
        ("b1292-player-world", world),
        ("b1292-player-no-n4n0", bare),
        ("b1292-player-osc", osc),
        ("b1292-player-osc-here", osc_here),
        ("b1292-player-closed", closed),
        ("b1292-player-vr", vr),
        ("b1292-player-mac", mac),
    ];
    for (name, snapshot) in scenes {
        scenarios.push(Scenario {
            name,
            page: Page::Home,
            snapshot,
            frames: 60,
            open_detail: false,
            toasts: vec![],
            pointer: None,
            scroll: 0.0,
            world: None,
            home: None,
            library: None,
        });
    }
}

/// Before frame `f`: the points' window is opened; in a `b1292-still-*` scene a made-up avatar stands there, waited for, and what asks for less motion holds.
pub(super) fn still(ctx: &egui::Context, app: &mut App, name: &str, f: u32) {
    if name == POINTS && f == 30 {
        let window = app.explorer_window_mut();
        window.stand_in(Some(Vec::new()), Default::default());
        window.pressed(egui::Rect::from_min_size(egui::pos2(900.0, 7.0), egui::vec2(130.0, 30.0)));
    }
    let Some((_, [here, system, battery], mac)) = STILL.into_iter().find(|s| s.0 == name) else { return };
    if f == 0 {
        still_line::stage(ctx, still_line::Facts { by: StillBy { here, system, battery }, mac });
        super::b1252_figure::stage(ctx, app, name);
    }
    if (2..400).contains(&f) && !app.home_mut().character_mut().ready() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    if f == 400 && name.contains("-gallery") {
        figure::open(ctx, true);
    }
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str) {
    crate::hand_player::place::stage(ctx, name.ends_with("-mac"));
    app.home_mut().show_a_player(VIDEO, TITLE);
}
