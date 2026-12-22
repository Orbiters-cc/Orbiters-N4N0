//! Batch 1233, row 26 (appended to the scenario list): Explore groups in 3D, on a made-up graph shaped as a real account's
//! (`group_explore::crowd`: 223 friends, 5,000 groups, 2,500 shown), moved by the same pointer and wheel events as a person's.
//! - `explore-3d-flat`: the same graph in 2D, to compare;
//! - `explore-3d`: as it opens; `-turned`: after a drag; `-close`: after the wheel over a community;
//! - `-selected`: a group new to the person chosen, its details open; `-hover`: one pointed at;
//! - `-community`: a community's chip pressed; `-time`: the time view;
//! and `-fr` of each.

use super::{App, Scenario};
use crate::state::Snapshot;
use egui::{pos2, vec2, Event, Modifiers, PointerButton, Pos2, Vec2};
use orbiters_core::group_explore::{self as gx, Found, Input, View};

const NAMES: [&str; 8] = ["explore-3d-flat", "explore-3d", "explore-3d-turned", "explore-3d-close", "explore-3d-selected", "explore-3d-hover", "explore-3d-community", "explore-3d-time"];

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(home) = scenarios.iter().position(|s| s.name == "groups-home-several") else { return };
    for fr in [false, true] {
        for name in NAMES {
            let name: &'static str = if fr { Box::leak(format!("{name}-fr").into_boxed_str()) } else { name };
            let from = &scenarios[home];
            let mut snapshot = from.snapshot.clone();
            snapshot.settings.language = fr.then(|| "fr".to_string());
            scenarios.push(Scenario { name, page: from.page, snapshot, frames: 260, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
        }
    }
}

/// `base` with the made-up VRChat account of the groups' pictures signed in.
pub(crate) fn signed_in(base: &Snapshot) -> Snapshot {
    super::groups::signed_in(base)
}

/// The made-up graph's input, its first friends those of the snapshot's list (their names show in the details).
fn sample(snapshot: &Snapshot) -> Input {
    let mut input = gx::crowd(223, 5000);
    for (f, real) in input.friends.iter_mut().zip(snapshot.launcher.friends.iter()) {
        f.0 = real.id.clone();
    }
    input
}

/// Explore groups open on it, in 2D or 3D (also the bench's, `--gpu-bench frametime --groups`).
pub(crate) fn open(ctx: &egui::Context, app: &mut App, snapshot: &Snapshot, solid: bool, view: View, selected: bool) {
    super::groups::stage(ctx, app, "groups-home-several", snapshot, 0);
    let input = sample(snapshot);
    let mut found = None;
    if selected {
        let graph = gx::build(&input, view);
        // One in the middle of a community, with a few links.
        let node = graph.nodes.iter().skip(30).find(|n| !n.mine && n.community == 1);
        found = node.map(|n| &input.groups[n.group as usize]).map(|g| Found { id: g.id.clone(), name: g.name.clone(), short_code: g.short_code.clone(), discriminator: g.discriminator.clone(), description: "A made-up group of this sample. Weekly meetups on Saturdays, a cozy world, and new friends to make.".into(), member_count: g.member_count, online_count: Some(48), join_state: "request".into(), membership: "inactive".into(), ..Default::default() });
    }
    let id = found.as_ref().map(|f| f.id.clone());
    let state = app.home_mut().groups_mut();
    if solid {
        crate::pages::groups::stage::explore_3d(ctx, state, input, view, id.as_deref(), found);
    } else {
        crate::pages::groups::stage::explore(ctx, state, input, view, id.as_deref(), found);
    }
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, snapshot: &Snapshot, f: u32) {
    if !name.starts_with("explore-3d") || f != 0 {
        return;
    }
    let name = name.trim_end_matches("-fr");
    open(ctx, app, snapshot, name != "explore-3d-flat", if name == "explore-3d-time" { View::Time } else { View::Friends }, name == "explore-3d-selected");
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

/// What the person does at frame `f`, in a window of `size` (the picture is still from frame 70).
pub(super) fn act(name: &str, f: u32, size: Vec2) -> Vec<Event> {
    let name = name.trim_end_matches("-fr");
    let middle = pos2(size.x * 0.6, size.y * 0.6);
    match name {
        "explore-3d-turned" if f == 100 => vec![Event::PointerMoved(middle), button(middle, true)],
        "explore-3d-turned" if (101..=125).contains(&f) => vec![Event::PointerMoved(middle + vec2(9.0, 2.5) * (f - 100) as f32)],
        "explore-3d-turned" if f == 126 => vec![button(middle + vec2(225.0, 62.5), false)],
        "explore-3d-turned" if f == 180 => vec![Event::PointerGone],
        "explore-3d-close" if (100..125).contains(&f) => {
            let at = middle + vec2(size.x * 0.1, -size.y * 0.04);
            vec![Event::PointerMoved(at), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, 22.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel }]
        }
        "explore-3d-close" if f == 150 => vec![Event::PointerGone],
        // The second community's chip.
        "explore-3d-community" if f == 100 => vec![Event::PointerMoved(pos2(680.0, 172.0)), button(pos2(680.0, 172.0), true)],
        "explore-3d-community" if f == 101 => vec![button(pos2(680.0, 172.0), false), Event::PointerGone],
        "explore-3d-hover" if f == 120 => vec![Event::PointerMoved(middle)],
        _ => Vec::new(),
    }
}
