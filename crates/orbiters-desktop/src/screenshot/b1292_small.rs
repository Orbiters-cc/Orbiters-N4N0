//! Batch 1292: where the hand player's video is seen, said under it on Home with the button for the missing step; the Explorer points before
//! their first answer.

use super::{Page, Scenario};
use crate::app::App;
use orbiters_n4n0::hand::HandStatus;

const VIDEO: &str = "aqz-KE-bpKQ";
const TITLE: &str = "Big Buck Bunny";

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
    for (name, snapshot) in [("b1292-player-desktop", desktop), ("b1292-player-world", world), ("b1292-player-no-n4n0", bare), ("b1292-player-osc", osc)] {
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

pub(super) fn stage(app: &mut App) {
    app.home_mut().show_a_player(VIDEO, TITLE);
}
