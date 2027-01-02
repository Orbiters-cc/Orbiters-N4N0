//! `b1329-own-*` scenes: the avatar's own menu, what of it swings, and the one search over all of it, in Home's "Customize". A made-up
//! avatar with a made-up menu.

use super::{b1252_figure, b1252_home, Page, Scenario};
use crate::app::App;
use crate::home_character::from_file;
use orbiters_character::made_up::{character, dressed, Build};
use orbiters_character::parts::{Is, Part};
use orbiters_character::swings::Swing;
use orbiters_projects::character::{Control, Kind, Menu, Reads, Shows};
use std::sync::Arc;

const SCENES: [&str; 11] = ["b1329-own-closed", "b1329-own-menu", "b1329-own-menu-light", "b1329-own-menu-retro", "b1329-own-menu-reading", "b1329-own-menu-no-project", "b1329-own-moves", "b1329-own-moves-light", "b1329-own-search", "b1329-own-search-light", "b1329-own-none-found"];

/// Folders with a choice, a slider and switches; one is only partly read, and one not at all.
fn menu() -> Menu {
    let c = |path: &[&str], kind: Kind, param: &str, value: f32, now: f32, reads: Reads| Control { path: path.iter().map(|p| p.to_string()).collect(), kind, param: param.into(), value, now, reads, shows: Shows::default(), parts: vec![], brings: Default::default() };
    let eyes = ["Green", "Blue", "Amber", "Violet"].iter().enumerate().map(|(i, n)| c(&["Colors", "Eyes", n], Kind::Switch, "Eyes", i as f32, 0.0, Reads::Whole));
    let claws = ["Black", "White", "Pink"].iter().enumerate().map(|(i, n)| c(&["Hands", "Claw color", n], Kind::Switch, "ClawColor", i as f32, 0.0, Reads::Whole));
    let mut controls: Vec<Control> = eyes.collect();
    controls.extend([
        c(&["Colors", "Fur hue"], Kind::Slider, "Hue", 1.0, 0.0, Reads::Whole),
        c(&["Clothes", "Hoodie"], Kind::Switch, "Hoodie", 1.0, 1.0, Reads::Whole),
        c(&["Clothes", "Boots"], Kind::Switch, "Boots", 1.0, 0.0, Reads::Whole),
        c(&["Clothes", "Collar"], Kind::Switch, "Collar", 1.0, 0.0, Reads::Part),
        c(&["Hands", "Claws out"], Kind::Switch, "Claws", 1.0, 1.0, Reads::Whole),
        c(&["Lasers"], Kind::Switch, "Lasers", 1.0, 0.0, Reads::Not),
    ]);
    controls.extend(claws);
    Menu { controls, ..Default::default() }
}

fn shapes() -> Vec<(String, Option<String>, f32)> {
    let mut all: Vec<(String, Option<String>, f32)> = [("Claws long", "Hands", 0.0), ("Claws sharp", "Hands", 0.0), ("Claws flat", "Feet", 0.0)].map(|(n, of, own)| (n.to_string(), Some(of.to_string()), own)).into();
    all.extend((1..=211).map(|i| (format!("Body shape {i:03}"), None, 0.0)));
    all
}

/// Before frame `f` of a scene.
pub(crate) fn stage(ctx: &egui::Context, app: &mut App, name: &str, f: u32) {
    if !name.starts_with("b1329-own-") {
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
    if f != 400 {
        return;
    }
    let (clothes, host) = home.clothes_mut();
    let part = |name: &str| Part { name: name.into(), key: name.into(), worn: true, is: Is::Named, told: false };
    host.stage_parts(vec![part("Sweater"), part("Glasses"), part("Claw rings")]);
    host.stage_swings(&Swing::ALL, &[Swing::Hair]);
    host.stage_shapes(Some(shapes()), &[("Claws long", 0.7)]);
    match name {
        "b1329-own-menu-reading" => host.stage_menu(None, &[]),
        "b1329-own-menu-no-project" => host.stage_no_menu(),
        _ => host.stage_menu(Some(menu()), &[("Eyes", 2.0), ("Hue", 0.35)]),
    }
    clothes.open();
    (clothes.logic.menu, clothes.logic.moves) = (name.contains("-menu"), name.contains("-moves"));
    clothes.find = match name {
        "b1329-own-search" | "b1329-own-search-light" => "claw".into(),
        "b1329-own-none-found" => "wheels".into(),
        _ => String::new(),
    };
}

fn set(app: &mut App, param: &str, to: f32, held: bool) {
    let item = crate::home_character::menu::Item { name: String::new(), param: param.into(), value: 1.0, own: 0.0, parts: vec![], brings: Default::default() };
    app.home_mut().character_mut().set_param(&item, Some(to), held);
}

/// Its slider is held there.
pub(crate) fn slide(app: &mut App, to: f32) {
    set(app, "Hue", to, true);
}

/// One of its switches is pressed.
pub(crate) fn press(app: &mut App, on: bool) {
    set(app, "Boots", f32::from(on), false);
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(home) = scenarios.iter().find(|s| s.name == "b1252-lane").map(|s| s.snapshot.clone()) else { return };
    for name in SCENES {
        let mut snapshot = home.clone();
        let look = match name {
            n if n.ends_with("-light") => "b1252-figure-light",
            n if n.ends_with("-retro") => "b1252-figure-retro",
            _ => "b1252-figure",
        };
        snapshot.settings.appearance = b1252_figure::look(look, snapshot.settings.appearance.clone());
        scenarios.push(Scenario { name, page: Page::Home, snapshot, frames: 520, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}
