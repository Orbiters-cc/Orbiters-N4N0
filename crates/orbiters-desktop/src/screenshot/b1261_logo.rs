//! `b1261-logo-*` scenes (batch 1261): the N4N0 mark in the sidebar as its opening plays and under the pointer, each of its animations;
//! the grid a press on it opens, as its marks appear, at rest and with the pointer over one; its row in Settings, Appearance, and the
//! grid out of that row's button; the grid in Retro, Pixel art, ASCII and a see-through window.

use super::{Page, Scenario};
use crate::app::App;
use egui::Pos2;
use orbiters_core::appearance::LogoAnimation::{self, CityBlock, Departures, InOneGo, Typed};
use orbiters_core::appearance::{Background, WindowTheme};
use orbiters_ui::n4n0_logo::Duo;
use orbiters_ui::widgets;

const OPENING: [(&str, LogoAnimation); 4] =
    [("b1261-logo-opening-typed", Typed), ("b1261-logo-opening-departures", Departures), ("b1261-logo-opening-city", CityBlock), ("b1261-logo-opening-pen", InOneGo)];
const HOVER: [(&str, LogoAnimation); 4] =
    [("b1261-logo-hover-typed", Typed), ("b1261-logo-hover-departures", Departures), ("b1261-logo-hover-city", CityBlock), ("b1261-logo-hover-pen", InOneGo)];
/// The grid opened by a press, and how many frames later it is shown.
const GRID: [(&str, u32); 3] = [("b1261-logo-grid-appears", 40), ("b1261-logo-grid", 160), ("b1261-logo-grid-hover", 190)];
const PRESS: u32 = 40;
/// The grid as its marks appear, in the window's other looks.
const LOOKS: [&str; 4] = ["b1261-logo-grid-retro", "b1261-logo-grid-pixels", "b1261-logo-grid-ascii", "b1261-logo-grid-see-through"];

fn scene(name: &'static str, page: Page, snapshot: crate::state::Snapshot, frames: u32) -> Scenario {
    Scenario { name, page, snapshot, frames, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios.iter().find(|s| s.name == "title-free-space-popup").unwrap_or(&scenarios[0]).snapshot.clone();
    let with = |logo| {
        let mut s = base.clone();
        s.settings.appearance.logo = Some(logo);
        s
    };
    scenarios.extend(OPENING.iter().map(|(name, logo)| scene(name, Page::Home, with(*logo), 36)));
    scenarios.extend(HOVER.iter().map(|(name, logo)| scene(name, Page::Home, with(*logo), 120)));
    scenarios.extend(GRID.iter().map(|(name, after)| scene(name, Page::Home, with(Typed), PRESS + after)));
    for (i, name) in LOOKS.into_iter().enumerate() {
        let mut s = with(Typed);
        s.settings.appearance.theme = [WindowTheme::Retro, WindowTheme::PixelArt, WindowTheme::Ascii].get(i).copied();
        if s.settings.appearance.theme.is_none() {
            s.settings.appearance.background = Background::SeeThrough;
        }
        scenarios.push(scene(name, Page::Home, s, PRESS + 62));
    }
    scenarios.push(scene("b1261-logo-settings", Page::Settings, with(InOneGo), 130));
    scenarios.push(scene("b1261-logo-settings-grid", Page::Settings, with(InOneGo), 330));
}

pub(super) fn stage(app: &mut App, name: &str, f: u32) {
    if f > 0 || !name.starts_with("b1261-logo-") {
        return;
    }
    widgets::watch_controls();
    if name == LOOKS[3] {
        crate::see_through::made();
    }
    if name.starts_with("b1261-logo-settings") {
        app.open_settings("appearance.logo", 0.0);
        app.settings_mut().quietly();
    }
    if name.starts_with("b1261-logo-opening") {
        app.open_logo();
    }
}

fn middle(ctx: &egui::Context, label: &str) -> Option<Pos2> {
    widgets::control(ctx, label).map(|(r, _)| r.center())
}

/// Where the pointer is on frame `f`.
pub(super) fn pointer(ctx: &egui::Context, name: &str, f: u32) -> Option<Pos2> {
    match name {
        _ if name.starts_with("b1261-logo-hover") && f > 20 => middle(ctx, crate::pages::logo_menu::TITLE).map(|p| p - egui::vec2(36.0, 3.0)),
        "b1261-logo-grid-hover" if f > PRESS + 130 => middle(ctx, Duo::CityBlock.name()).map(|p| p + egui::vec2(12.0, -14.0)),
        _ => None,
    }
}

/// What is pressed on frame `f`: the mark, or the button of its row.
pub(super) fn press(ctx: &egui::Context, name: &str, f: u32) -> Option<Pos2> {
    match name {
        _ if name.starts_with("b1261-logo-grid") && f == PRESS => middle(ctx, crate::pages::logo_menu::TITLE),
        "b1261-logo-settings-grid" if f == 120 => middle(ctx, Duo::InOneGo.name()),
        _ => None,
    }
}
