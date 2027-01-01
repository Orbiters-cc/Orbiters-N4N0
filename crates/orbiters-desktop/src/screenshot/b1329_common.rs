//! Batch 1329 (appended to the scenario list): the friends in common, on made-up people only.
//! - `common-few`, `-many` (100), `-all` (320, all of them shown, scrolled into): the list in a person's profile; `-none`, `-not-shared`,
//!   `-named` (they share nothing, others named them), `-reading`, `-rest` (some known, the rest still read), `-own-off`, `-not-now`: what it
//!   says instead; `-stranger`: somebody who is no friend;
//! - `known-20`, `known-100`, `known-300`: the friends' graph with somebody pointed at who knows so many; `-turned`: turned a little, then held still, with the
//!   pointer held on them; `-near`: from close by;
//! each also `-de`, `-ru` or `-ja` for a few.

use super::{App, Scenario};
use egui::{pos2, vec2, Event, Modifiers, PointerButton, Pos2, Rect};
use orbiters_core::friend_graph::{self as fg, InCommon, Input, Known};
use orbiters_core::launcher::LauncherState;
use std::cell::Cell;

const NAMES: [&str; 20] = ["common-few", "common-many", "common-all", "common-none", "common-not-shared", "common-named", "common-reading", "common-rest", "common-own-off", "common-not-now", "common-stranger", "known-20", "known-100", "known-300", "known-100-turned", "known-300-turned", "known-20-near", "known-100-near", "known-300-near", "known-over"];
const SAID: [(&str, &str); 7] = [("common-many-de", "de"), ("common-named-de", "de"), ("common-own-off-de", "de"), ("common-not-shared-ru", "ru"), ("common-rest-ru", "ru"), ("common-many-ja", "ja"), ("known-100-de", "de")];
/// The list's friend who is looked at: in the middle of a circle, none of the made-up sample.
pub(crate) const WHO: usize = 40;

thread_local! {
    /// Where they stand in the graph, as it was drawn last.
    static PLACE: Cell<Option<Pos2>> = const { Cell::new(None) };
    /// Where they were pressed.
    static PRESSED: Cell<Pos2> = const { Cell::new(Pos2::ZERO) };
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(home) = scenarios.iter().position(|s| s.name == "groups-home-several") else { return };
    for (name, language) in NAMES.iter().map(|n| (*n, None)).chain(SAID.iter().map(|(n, l)| (*n, Some(*l)))) {
        let from = &scenarios[home];
        let mut snapshot = from.snapshot.clone();
        snapshot.settings.language = language.map(str::to_string);
        let all = plain(name) == "common-all";
        scenarios.push(Scenario { name, page: from.page, snapshot, frames: if name.ends_with("-turned") { 330 } else if name.starts_with("known-") { 280 } else { 130 }, open_detail: false, toasts: vec![], pointer: all.then_some(pos2(830.0, 560.0)), scroll: if all { 900.0 } else { 0.0 }, world: None, home: None, library: None });
    }
}

fn plain(name: &str) -> &str {
    SAID.iter().find(|(n, _)| *n == name).map_or(name, |(n, l)| n.trim_end_matches(l).trim_end_matches('-'))
}

/// The made-up list, one in nine with a long name.
pub(crate) fn list(n: usize) -> LauncherState {
    let mut data = super::b1260_graph::list(n);
    for (i, f) in data.friends.iter_mut().enumerate().filter(|(i, _)| i % 9 == 4) {
        f.name = ["Marmalade of the Northern Lights", "Professor Biscuit Underhill", "xX_MidnightSparrow_Xx", "夜更かしのきつね"][i / 9 % 4].into();
    }
    data
}

/// Made-up friends of whom the one at [`WHO`] knows `known`.
pub(crate) fn who_knows(friends: usize, known: usize) -> Input {
    let mut input = fg::made_up(friends, friends, 9);
    let others: Vec<u32> = (0..friends as u32).filter(|i| *i as usize != WHO).collect();
    // (Those in reach of a friend are spread over every circle.)
    let step = others.len() / known.max(1);
    let with: Vec<u32> = if known > others.len() / 2 { others[..known.min(others.len())].to_vec() } else { others.iter().step_by(step.max(1)).take(known).copied().collect() };
    input.refused.retain(|i| *i as usize != WHO);
    input.common.retain(|(i, _)| *i as usize != WHO);
    for (_, list) in &mut input.common {
        list.retain(|i| *i as usize != WHO);
    }
    input.common.push((WHO as u32, with));
    input
}

/// A known one pointed at, now: where they stand.
pub(crate) fn place() -> Option<Pos2> {
    PLACE.get()
}

pub(crate) fn look(app: &mut App) {
    PLACE.set(app.home_mut().launcher_mut().stand_in_graph_place(WHO));
}

fn start(ctx: &egui::Context, app: &mut App, data: LauncherState) {
    let icons: Vec<String> = data.friends.iter().map(|f| f.look.icon.clone()).filter(|icon| !icon.is_empty()).collect();
    super::launcher::stand_in(ctx, app, data);
    let state = app.home_mut().launcher_mut();
    for icon in icons {
        let texture = ctx.load_texture(icon.clone(), super::launcher::picture(&icon), egui::TextureOptions::LINEAR);
        state.provide_picture(&icon, texture);
    }
}

pub(crate) fn stage(ctx: &egui::Context, app: &mut App, name: &str, f: u32) {
    let name = plain(name);
    if let Some(scene) = name.strip_prefix("known-") {
        let known: usize = scene.split('-').next().and_then(|n| n.parse().ok()).unwrap_or(45);
        let n = if known > 200 { 420 } else { 223 };
        match f {
            0 => start(ctx, app, list(n)),
            60 => super::b1260_graph::open(ctx, app, who_knows(n, known)),
            _ if f > 60 => look(app),
            _ => {}
        }
        return;
    }
    let Some(scene) = name.strip_prefix("common-") else { return };
    let (known, n) = match scene {
        "few" => (Known::All, 5),
        "many" => (Known::All, 100),
        "all" => (Known::All, 320),
        "not-shared" => (Known::NotShared, 0),
        "named" => (Known::NotShared, 4),
        "reading" => (Known::Coming, 0),
        "rest" => (Known::Coming, 7),
        "own-off" => (Known::OwnOff, 0),
        "not-now" => (Known::NotNow, 0),
        "stranger" => (Known::All, 14),
        _ => (Known::All, 0),
    };
    if f == 0 {
        let mut data = list(420);
        if let Some(p) = data.profile.as_mut() {
            p.mutual_friends = match scene { "reading" | "rest" => Some(11), "many" => Some(102), _ if known == Known::All => Some(n as u32), _ => None };
        }
        start(ctx, app, data);
    }
    if f == 30 {
        let state = app.home_mut().launcher_mut();
        let data = list(420);
        let who = data.profile.as_ref().map(|p| p.friend.id.clone()).unwrap_or_default();
        let from = Rect::from_min_size(pos2(954.0, 348.0), vec2(306.0, 54.0));
        if scene == "stranger" {
            state.open_met_profile(ctx, "usr_00000000-0000-4000-8000-0000000000ab", "River", from);
        } else {
            state.open_profile(ctx, &who, from);
        }
        let with = data.friends.iter().filter(|f| f.id != who).step_by(if n > 200 { 1 } else { 3 }).take(n).map(|f| f.id.clone()).collect();
        state.stand_in_common(InCommon { with, known, unnamed: if scene == "many" { 2 } else { 0 } }, scene == "all");
    }
}

/// What the person does at frame `f`.
pub(super) fn act(name: &str, f: u32) -> Vec<Event> {
    let name = plain(name);
    let Some(at) = place().filter(|_| name.starts_with("known-")) else { return Vec::new() };
    let wheel = |y: f32| vec![Event::PointerMoved(at), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, y), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel }];
    let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    match f {
        170..=182 if name.ends_with("-near") => wheel(22.0),
        215 if name != "known-over" => vec![Event::PointerMoved(at)],
        230 if name.ends_with("-turned") => {
            PRESSED.set(at);
            vec![press(true)]
        }
        // (From where it was pressed, not from where they are by now.)
        231..=262 if name.ends_with("-turned") => vec![Event::PointerMoved(PRESSED.get() + vec2(3.0, 1.0) * (f - 230) as f32)],
        _ => Vec::new(),
    }
}
