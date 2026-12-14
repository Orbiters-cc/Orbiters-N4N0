//! Batch 1215, Explore groups (appended to the scenario list): Home's Groups title with Explore, and the graph on a large
//! made-up sample (`group_explore::synthetic`, said so on the page), in English and French. Nothing is asked of the service.
//! - `explore-groups-home`: Explore at the right of the section's title;
//! - `explore-groups-home-none`: the same with no group run (the title stays, for Explore);
//! - `explore-groups-friends`: the friends' view, 1,100 friends in 2,600 groups;
//! - `explore-groups-selected`: a group new to the person chosen, its details and Request to join;
//! - `explore-groups-member`: one of the person's own groups chosen;
//! - `explore-groups-reading`: 237 of 1,104 friends read;
//! - `explore-groups-time`: the time view;
//! - `explore-groups-empty`: nothing read yet;
//! and `-fr` of each.

use super::{App, Scenario};
use crate::state::Snapshot;
use orbiters_core::group_explore::{self as gx, Found, Input, View};

const NAMES: [&str; 8] = ["explore-groups-home", "explore-groups-home-none", "explore-groups-friends", "explore-groups-selected", "explore-groups-member", "explore-groups-reading", "explore-groups-time", "explore-groups-empty"];

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let Some(home) = scenarios.iter().position(|s| s.name == "groups-home-several") else { return };
    for fr in [false, true] {
        for name in NAMES {
            let name: &'static str = if fr { Box::leak(format!("{name}-fr").into_boxed_str()) } else { name };
            let from = &scenarios[home];
            let mut snapshot = from.snapshot.clone();
            snapshot.settings.language = fr.then(|| "fr".to_string());
            let at_home = base(name).starts_with("explore-groups-home");
            scenarios.push(Scenario { name, page: from.page, snapshot, frames: 110, splash: false, open_detail: false, toasts: vec![], pointer: None, scroll: if at_home { 6000.0 } else { 0.0 }, world: None, home: None, library: None });
        }
    }
}

fn base(name: &str) -> &str {
    name.trim_end_matches("-fr")
}

/// The sample, its first friends those of the snapshot's list (their names show in the details).
fn sample(snapshot: &Snapshot, friends: usize, groups: usize) -> Input {
    let mut input = gx::synthetic(friends, groups);
    for (f, real) in input.friends.iter_mut().zip(snapshot.launcher.friends.iter()) {
        f.0 = real.id.clone();
    }
    input
}

/// The heaviest group of the friends' view that is (or is not) the person's own.
fn heaviest(input: &Input, mine: bool) -> Option<String> {
    let g = gx::build(input, View::Friends);
    g.nodes.iter().find(|n| n.mine == mine).map(|n| input.groups[n.group as usize].id.clone())
}

pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, snapshot: &Snapshot, f: u32) {
    if !name.starts_with("explore-groups-") || f != 0 {
        return;
    }
    let name = base(name);
    let home = if name == "explore-groups-home-none" { "groups-home-none" } else { "groups-home-several" };
    super::groups::stage(ctx, app, home, snapshot, 0);
    if name.starts_with("explore-groups-home") {
        return;
    }
    let state = app.home_mut().groups_mut();
    let mut input = sample(snapshot, 1100, 2600);
    let (mut view, mut selected, mut found) = (View::Friends, None, None);
    match name {
        "explore-groups-selected" => {
            let id = heaviest(&input, false);
            found = id.as_ref().map(|id| {
                let g = input.groups.iter().find(|g| &g.id == id).unwrap();
                Found { id: id.clone(), name: g.name.clone(), short_code: g.short_code.clone(), discriminator: g.discriminator.clone(), description: "A made-up group of this sample. Weekly meetups on Saturdays, a cozy world, and new friends to make.".into(), member_count: g.member_count, online_count: Some(48), join_state: "request".into(), membership: "inactive".into(), ..Default::default() }
            });
            selected = id;
        }
        "explore-groups-member" => {
            let id = heaviest(&input, true);
            found = id.as_ref().map(|id| {
                let g = input.groups.iter().find(|g| &g.id == id).unwrap();
                Found { id: id.clone(), name: g.name.clone(), member_count: g.member_count, join_state: "open".into(), membership: "member".into(), ..Default::default() }
            });
            selected = id;
        }
        "explore-groups-reading" => {
            input = sample(snapshot, 237, 2600);
            input.progress = gx::Progress { friends: 1104, read: 237, hidden: 9 };
            input.next_in = Some(7);
        }
        "explore-groups-time" => view = View::Time,
        "explore-groups-empty" => {
            input = Input { progress: gx::Progress { friends: 1104, read: 0, hidden: 0 }, next_in: Some(3), ..Default::default() };
        }
        _ => {}
    }
    crate::pages::groups::stage::explore(ctx, state, input, view, selected.as_deref(), found);
}
