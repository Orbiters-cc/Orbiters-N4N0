//! Batch 1216, the window's shell (appended to the scenario list):
//! - `launcher-b1216-settings`: Settings chosen, its entry under the side's statuses, the rank in the top bar;
//! - `b1216-automation-tab`: Home with a friend alert kept: the Automation entry in the side (absent in every scene
//!   without one, `launcher-points` for one);
//! - `explore-groups-b1216-starting`, `-reading`, `-paused`, `-signed-out`: Explore groups while the crawl starts, reads
//!   (nothing on the graph yet: its bar, words and last steps in the card), is paused by VRChat's rate limit over a graph,
//!   and waits for a VRChat sign-in.
//!
//! Also look at, after this batch: `launcher-points*` (the rank moved from the banner to the top bar), `launcher-b1201c3-*-list`
//! (All automations in the Notifications list), `launcher-modal-heatmap-scrolled` (the profile's foot corners),
//! `b1215-sidebar-dev` (Discord on the version's line) and any Home scene (Where's Home world card).

use super::{App, Page, Scenario};
use crate::state::Snapshot;
use orbiters_core::group_explore::{self as gx, Crawl, Did, Doing, Input, Pause, View};

pub(super) const EXPLORE: [&str; 4] = ["explore-groups-b1216-starting", "explore-groups-b1216-reading", "explore-groups-b1216-paused", "explore-groups-b1216-signed-out"];

fn scene(name: &'static str, page: Page, snapshot: Snapshot) -> Scenario {
    Scenario { name, page, snapshot, frames: 110, splash: false, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None }
}

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    if let Some(points) = scenarios.iter().find(|s| s.name == "launcher-points").map(|s| s.snapshot.clone()) {
        scenarios.push(scene("launcher-b1216-settings", Page::Settings, points));
    }
    if let Some(auto) = scenarios.iter().find(|s| s.name == "b1215-automation").map(|s| s.snapshot.clone()) {
        scenarios.push(scene("b1216-automation-tab", Page::Home, auto));
    }
    if let Some(home) = scenarios.iter().find(|s| s.name == "groups-home-several") {
        let (page, snapshot) = (home.page, home.snapshot.clone());
        for name in EXPLORE {
            scenarios.push(scene(name, page, snapshot.clone()));
        }
    }
}

/// Before the scene's state is handed to its service: `b1216-automation-tab` is signed in as `b1215-automation` is (the
/// stand-in Orbiters member its VRChat sign-in is verified for, and its automations' account), else the service blanks
/// the list and the tab rightly stays away.
pub(super) fn before(ctl: &crate::controller::Controller, sc: &Scenario) {
    if sc.name != "b1216-automation-tab" {
        return;
    }
    if let Some(v) = sc.snapshot.vrchat_login.verified_for.as_ref() {
        ctl.stand_in_vrchat_member(&v.member);
    }
    if let Some(account) = sc.snapshot.automations.account.as_ref() {
        ctl.automations_stand_in(account);
    }
}

/// The crawl as the service says it, `next_in` seconds from now, its steps the last minutes'.
fn crawl(doing: Doing, next_in: i64, steps: &[Did]) -> Crawl {
    let now = crate::controller::unix_ms() as i64 / 1000;
    let mut c = Crawl { doing, next_at: now + next_in, steps: Vec::new() };
    for (i, did) in steps.iter().enumerate() {
        c.note(now - 12 * (steps.len() - i) as i64, did.clone());
    }
    c
}

fn read(who: &str, groups: u32) -> Did {
    Did::Read { who: who.into(), groups }
}

/// After Explore's own staging (`b1215_groups::stage`, frame 0): the graph's input with the crawl's state.
pub(super) fn stage(ctx: &egui::Context, app: &mut App, name: &str, snapshot: &Snapshot, f: u32) {
    if f != 0 || !EXPLORE.contains(&name) {
        return;
    }
    let names: Vec<String> = snapshot.launcher.friends.iter().map(|f| f.name.clone()).collect();
    // The snapshot's friends, else the made-up names the other scenes use.
    const SAMPLES: [&str; 7] = ["Nova Sample", "Pebble Comet", "Marble Otter", "Velvet Static", "Pixel Fox", "Mochi Byte", "Quiet Lynx"];
    let who = |i: usize| names.get(i).cloned().unwrap_or_else(|| SAMPLES[i % SAMPLES.len()].to_string());
    let progress = |read: usize| gx::Progress { friends: 223, read, hidden: read / 9 };
    let input = match name {
        "explore-groups-b1216-starting" => Input { progress: progress(0), crawl: crawl(Doing::Starting, 0, &[]), ..Default::default() },
        "explore-groups-b1216-reading" => Input {
            progress: progress(4),
            crawl: crawl(Doing::Friends, 7, &[read(&who(0), 12), Did::Hidden { who: who(1) }, read(&who(2), 3), read(&who(3), 27)]),
            ..Default::default()
        },
        "explore-groups-b1216-paused" => {
            let mut input = gx::synthetic(84, 900);
            for (f, real) in input.friends.iter_mut().zip(snapshot.launcher.friends.iter()) {
                f.0 = real.id.clone();
            }
            input.progress = progress(84);
            input.crawl = crawl(Doing::Paused(Pause::RateLimited), 14 * 60, &[read(&who(4), 8), read(&who(5), 15), read(&who(6), 2), Did::Paused(Pause::RateLimited)]);
            input
        }
        _ => Input { progress: progress(37), crawl: crawl(Doing::SignedOut, 0, &[read(&who(0), 12), Did::Paused(Pause::Session)]), ..Default::default() },
    };
    crate::pages::groups::stage::explore(ctx, app.home_mut().groups_mut(), input, View::Friends, None, None);
}
