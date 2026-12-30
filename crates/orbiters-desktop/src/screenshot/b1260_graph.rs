//! Batch 1260 (appended to the scenario list): the friends' graph over Home, and Explore groups' placements and pictures, on made-up
//! people and groups.
//! - `graph-button`: the counts over the friends list with their Graph button;
//!   `-narrow` in the drawer of a narrow window (with `--width 880`), as is `graph-friends-narrow`;
//! - `graph-friends-flight`: the pictures halfway from their rows to their places; `-back`: on their way home;
//! - `graph-friends`: 223 friends, all read; `-half`: a hundred read; `-refused`: most share nothing; `-start`: nobody read yet;
//!   `-vrcx`: taken over from other programs, most of it old; `-given`: from another computer; both also over the desktop (`-seen-through`);
//!   `-off`: the account itself takes no part; `-hover`, `-near` and `-circle`: one pointed at, come close, a circle's chip pressed;
//! - `graph-groups`, `-size`, `-post`, `-time`: each placement in 3D, `-flat…` in 2D, `-glide` halfway from one to another, `-near` its
//!   pictures from close by;
//! and `graph-button-<language>`, `graph-friends-<language>` for a few long ones.

use super::{App, Scenario};
use crate::state::Snapshot;
use egui::{pos2, vec2, Event, Modifiers, PointerButton, Pos2, Vec2};
use orbiters_core::friend_graph::{self as fg, Access, Input, Origin};
use orbiters_core::group_explore::{self as gx, placement::Placement, View};
use orbiters_core::launcher::{GroupKind, LauncherState, Presence, Whereabouts};

const FRIENDS: [&str; 17] = ["graph-button", "graph-button-narrow", "graph-friends-narrow", "graph-friends", "graph-friends-flight", "graph-friends-back", "graph-friends-half", "graph-friends-refused", "graph-friends-start", "graph-friends-vrcx", "graph-friends-given", "graph-friends-seen-through", "graph-friends-given-seen-through", "graph-friends-off", "graph-friends-hover", "graph-friends-near", "graph-friends-circle"];
const GROUPS: [&str; 10] = ["graph-groups", "graph-groups-size", "graph-groups-post", "graph-groups-time", "graph-groups-flat", "graph-groups-flat-size", "graph-groups-flat-post", "graph-groups-glide", "graph-groups-near", "graph-groups-flat-near"];
const SAID: [(&str, &str); 8] = [("graph-button-fr", "fr"), ("graph-button-de", "de"), ("graph-button-ru", "ru"), ("graph-button-ja", "ja"), ("graph-friends-half-fr", "fr"), ("graph-friends-half-de", "de"), ("graph-friends-half-ja", "ja"), ("graph-groups-size-ru", "ru")];
/// The graph opens at this frame: the list has settled.
const OPENS: u32 = 60;

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(home) = scenarios.iter().position(|s| s.name == "groups-home-several") else { return };
    for (name, language) in FRIENDS.iter().chain(&GROUPS).map(|n| (*n, None)).chain(SAID.iter().map(|(n, l)| (*n, Some(*l)))) {
        let from = &scenarios[home];
        let mut snapshot = from.snapshot.clone();
        snapshot.settings.language = language.map(str::to_string);
        if name.ends_with("-seen-through") {
            snapshot.settings.appearance.background = orbiters_core::appearance::Background::SeeThrough;
        }
        let frames = match name {
            "graph-friends-flight" => OPENS + 44,
            "graph-friends-back" => 260 + 22,
            "graph-groups-glide" => 160 + 27,
            _ => 280,
        };
        scenarios.push(Scenario { name, page: from.page, snapshot, frames, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

/// The launcher's made-up list, `n` long, everyone with an address of a picture.
pub(crate) fn list(n: usize) -> LauncherState {
    const FIRST: [&str; 17] = ["Velvet", "Byte", "Sunny", "Neon", "Cosmo", "Pebble", "Static", "Juniper", "Echo", "Tofu", "Glimmer", "Marble", "Pixel", "Clover", "Nori", "Ember", "Mochi"];
    const LAST: [&str; 13] = ["Comet", "Wolf", "Otter", "Lynx", "Moth", "Kitsune", "Drake", "Finch", "Bear", "Hare", "Newt", "Crow", "Seal"];
    let mut data = super::launcher::data("launcher-list");
    let sample = data.friends.clone();
    data.friends = (0..n)
        .map(|i| {
            let mut f = sample[i % sample.len()].clone();
            f.name = format!("{} {}", FIRST[i % FIRST.len()], LAST[(i * 5 + i / 17) % LAST.len()]);
            if i >= sample.len() {
                f.id = format!("usr_{i:08x}-0000-4000-8000-{i:012x}");
                f.favourite_groups.clear();
                if i % 3 != 0 {
                    (f.presence, f.whereabouts) = (Presence::Offline, Whereabouts::Offline);
                }
            }
            // (One in thirty has none.)
            f.look.icon = if i % 30 == 17 { String::new() } else { format!("https://pictures.invalid/icon/{i}") };
            f
        })
        .collect();
    // (Whose profile is read is who they are in the list: their window has the name and the picture of their row.)
    if let Some(p) = data.profile.as_mut() {
        if let Some(f) = data.friends.iter().find(|f| f.id == p.friend.id) {
            (p.friend.name, p.friend.look.icon) = (f.name.clone(), f.look.icon.clone());
        }
    }
    // Everyone in their section.
    for f in data.friends.iter().skip(sample.len()) {
        let kind = match f.presence {
            Presence::InGame => GroupKind::InGame,
            Presence::Website => GroupKind::Website,
            Presence::Offline => GroupKind::Offline,
        };
        if let Some(group) = data.groups.iter_mut().find(|g| g.kind == kind) {
            group.members.push(f.id.clone());
        }
    }
    data
}

/// The friends' graph up over Home, `known` of it (also the bench's, `--gpu-bench frametime --friends <n>`).
pub(crate) fn open(ctx: &egui::Context, app: &mut App, known: Input) {
    app.home_mut().launcher_mut().stand_in_graph(ctx, known, std::sync::Arc::new(super::launcher::picture));
}

fn known(name: &str) -> Input {
    match name {
        "graph-friends-half" => fg::made_up(223, 100, 6),
        "graph-friends-refused" => fg::made_up(223, 223, 1),
        "graph-friends-start" => fg::made_up(223, 0, 0),
        "graph-friends-vrcx" => Input { from: vec![Origin::Vrcx, Origin::Vrcnext], old: 180, ..reads_again() },
        "graph-friends-given" | "graph-friends-given-seen-through" => Input { given: true, ..fg::made_up(223, 214, 9) },
        "graph-friends-seen-through" => fg::made_up(223, 2, 0),
        "graph-friends-off" => Input { access: Access::OwnOff, ..fg::made_up(223, 0, 0) },
        _ => fg::made_up(223, 223, 9),
    }
}

/// Everyone drawn, some from long ago.
fn reads_again() -> Input {
    let mut input = fg::made_up(223, 223, 9);
    input.crawl.doing = gx::Doing::Friends;
    input
}

fn plain(name: &str) -> &str {
    SAID.iter().find(|(n, _)| *n == name).map_or(name, |(n, l)| n.trim_end_matches(l).trim_end_matches('-'))
}

pub(crate) fn stage(ctx: &egui::Context, app: &mut App, name: &str, snapshot: &Snapshot, f: u32) {
    if !name.starts_with("graph-") {
        return;
    }
    let name = plain(name);
    if name.starts_with("graph-groups") {
        return groups(ctx, app, name, snapshot, f);
    }
    if f == 0 {
        if name.ends_with("-seen-through") {
            crate::see_through::made();
        }
        let list = list(223);
        let icons: Vec<String> = list.friends.iter().map(|f| f.look.icon.clone()).filter(|icon| !icon.is_empty()).collect();
        super::launcher::stand_in(ctx, app, list);
        let state = app.home_mut().launcher_mut();
        for icon in icons {
            let texture = ctx.load_texture(icon.clone(), super::launcher::picture(&icon), egui::TextureOptions::LINEAR);
            state.provide_picture(&icon, texture);
        }
    }
    if f == 5 && name.ends_with("-narrow") {
        app.home_mut().launcher_mut().open_drawer(ctx);
    }
    if f == OPENS && !name.starts_with("graph-button") {
        open(ctx, app, known(name));
    }
    if f == 260 && name == "graph-friends-back" {
        app.home_mut().launcher_mut().stand_in_graph_close(ctx);
    }
}

fn groups(ctx: &egui::Context, app: &mut App, name: &str, snapshot: &Snapshot, f: u32) {
    let by = if name.ends_with("-size") { Placement::Size } else if name.ends_with("-post") { Placement::LastPost } else if name.ends_with("-time") { Placement::TimeSpent } else { Placement::Shared };
    if f == 0 {
        super::groups::stage(ctx, app, "groups-home-several", snapshot, 0);
        let input = sample(5000);
        let state = app.home_mut().groups_mut();
        if name.contains("-flat") {
            crate::pages::groups::stage::explore(ctx, state, input, View::Friends, None, None);
        } else {
            crate::pages::groups::stage::explore_3d(ctx, state, input, View::Friends, None, None);
        }
    }
    if f == 1 {
        crate::pages::groups::stage::explore_pictures(ctx, app.home_mut().groups_mut(), icons());
    }
    if (f == 1 && by != Placement::Shared) || (f == 160 && name == "graph-groups-glide") {
        let by = if by == Placement::Shared { Placement::Size } else { by };
        crate::pages::groups::stage::explore_by(ctx, app.home_mut().groups_mut(), by);
    }
}

/// A made-up group's picture for an address that ends in its number.
pub(crate) fn icons() -> crate::worlds::StandIn {
    std::sync::Arc::new(|url| {
        let img = super::groups::icon(url.rsplit('/').next().and_then(|n| n.parse().ok()).unwrap_or(0));
        egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
    })
}

/// Made-up groups as a real account's: most have a picture and are known by their last post, a few by the time spent there.
pub(crate) fn sample(groups: usize) -> gx::Input {
    let mut input = gx::crowd(223, groups);
    let now = crate::controller::unix_ms() as i64 / 1000;
    for (i, g) in input.groups.iter_mut().enumerate() {
        g.icon_url = if i % 11 == 3 { String::new() } else { format!("https://pictures.invalid/icon/{i}") };
        let k = (i as u32).wrapping_mul(2_654_435_761) >> 8;
        g.member_count = (i % 40 != 9).then(|| 3 + (f64::from(k % 10_000) / 10_000.0).powi(5).mul_add(60_000.0, f64::from(k % 90)) as u32);
        g.last_post = match k % 10 {
            0 | 1 => None,
            2 | 3 => Some(0),
            n => Some(now - i64::from(k % 97) * 86_400 * [1, 1, 1, 1, 1, 3, 8, 14][n as usize - 2]),
        };
    }
    input.time = (0..groups as u32).filter(|g| g % 9 == 0).map(|g| (g, i64::from(g % 53).pow(3) * 7 + 600)).collect();
    input
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

/// What the person does at frame `f`, in a window of `size`.
pub(crate) fn act(name: &str, f: u32, size: Vec2) -> Vec<Event> {
    let middle = pos2(size.x * 0.5, size.y * 0.56);
    let wheel = |at: Pos2, y: f32| vec![Event::PointerMoved(at), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, y), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel }];
    match name {
        "graph-friends-hover" if f == 220 => vec![Event::PointerMoved(middle)],
        "graph-friends-near" if (170..195).contains(&f) => wheel(middle, 22.0),
        "graph-friends-near" if f == 215 => vec![Event::PointerGone],
        // The first circle's chip.
        "graph-friends-circle" if f == 170 => vec![Event::PointerMoved(pos2(330.0, 130.0)), button(pos2(330.0, 130.0), true)],
        "graph-friends-circle" if f == 171 => vec![button(pos2(330.0, 130.0), false), Event::PointerGone],
        "graph-groups-near" if (120..160).contains(&f) => wheel(pos2(size.x * 0.6, size.y * 0.56), 22.0),
        "graph-groups-flat-near" if (120..160).contains(&f) => wheel(pos2(size.x * 0.6, size.y * 0.56), 22.0),
        "graph-groups-near" | "graph-groups-flat-near" if f == 200 => vec![Event::PointerGone],
        _ => Vec::new(),
    }
}
